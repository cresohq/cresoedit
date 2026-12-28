//! Inline Git blame annotations shown at the end of the active cursor line.

use crate::workspace::render_cx::RenderCx;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use creso_core::{Document, DocumentId, PaneId};
use creso_git::{FileBlame, LineBlame};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{EditorState, RopeExt as _};
use gpui_kit::{
    AnyElement, AvailableSpace, Bounds, Context, IntoElement as _, ParentElement as _, Pixels,
    Styled as _, Window, canvas, div, point, px, size,
};

use crate::workspace::CresoWorkspace;

/// Skip running `git blame` on unusually large tracked files.
const MAX_BLAME_FILE_BYTES: usize = creso_core::MAX_GUTTER_DIFF_BYTES;
/// Horizontal spacing between the end of the line's text and the blame label (at 100% scale).
const BLAME_GAP_PX: f32 = 24.0;
/// Right margin inside the editor viewport to keep clear of the vertical scrollbar.
const BLAME_RIGHT_PADDING_PX: f32 = 12.0;
/// Minimum remaining horizontal width required before rendering the inline blame label.
const MIN_BLAME_WIDTH_PX: f32 = 48.0;
/// Maximum commit summary length (in Unicode scalar values) before truncating with an ellipsis.
const MAX_SUMMARY_CHARS: usize = 72;

const SECONDS_PER_MINUTE: i64 = 60;
const SECONDS_PER_HOUR: i64 = 3_600;
const SECONDS_PER_DAY: i64 = 86_400;
const SECONDS_PER_MONTH: i64 = 30 * SECONDS_PER_DAY;
const SECONDS_PER_YEAR: i64 = 365 * SECONDS_PER_DAY;

/// Cached `HEAD` Git blame data and its live line-remapped projection for one open document.
#[derive(Debug, Clone)]
pub(crate) struct EditorBlameCache {
    doc_path: PathBuf,
    head_text: Arc<str>,
    /// Shared with background remaps; its identity tells a late remap of a replaced cache apart.
    head_blame: Arc<FileBlame>,
    mapped: FileBlame,
}

impl EditorBlameCache {
    /// Creates a new blame cache and maps it onto `current_text`.
    pub(crate) fn new(
        doc_path: PathBuf,
        head_text: impl Into<Arc<str>>,
        head_blame: FileBlame,
        current_text: &str,
    ) -> Self {
        let head_text: Arc<str> = head_text.into();
        let mapped = head_blame.remap_to_text(&head_text, current_text);
        Self {
            doc_path,
            head_text,
            head_blame: Arc::new(head_blame),
            mapped,
        }
    }

    /// Recomputes the working-buffer line mapping after an in-memory edit.
    #[cfg(test)]
    pub(crate) fn remap(&mut self, current_text: &str) {
        self.mapped = self.head_blame.remap_to_text(&self.head_text, current_text);
    }

    /// Returns shared `HEAD` text and `HEAD` blame snapshot for background remapping.
    pub(crate) fn head_snapshot(&self) -> (Arc<str>, Arc<FileBlame>) {
        (Arc::clone(&self.head_text), Arc::clone(&self.head_blame))
    }

    /// Applies a line-remapped [`FileBlame`] computed on a background thread from the
    /// `head_blame` of a [`Self::head_snapshot`].
    ///
    /// Ignored when this cache was rebuilt in the meantime (for example after a branch switch),
    /// so a late remap of the old blame cannot replace the new one.
    pub(crate) fn apply_remapped(&mut self, head_blame: &Arc<FileBlame>, mapped: FileBlame) {
        if Arc::ptr_eq(&self.head_blame, head_blame) {
            self.mapped = mapped;
        }
    }

    /// Shared `HEAD` text allocation backing this cache.
    pub(crate) const fn head_text(&self) -> &Arc<str> {
        &self.head_text
    }

    /// Returns `true` when this cache was computed for `doc_path` (zero filesystem syscalls).
    pub(crate) fn matches_doc_path(&self, doc_path: &Path) -> bool {
        self.doc_path == doc_path
    }

    /// Returns the blame provenance for a 0-based line in the current buffer.
    pub(crate) fn line(&self, zero_based_line: usize) -> Option<LineBlame<'_>> {
        self.mapped.line(zero_based_line)
    }
}

/// Formats a Unix timestamp relative to `now_secs` (for example `"3 days ago"`).
pub(crate) fn format_relative_time(timestamp_secs: i64, now_secs: i64) -> String {
    let delta = now_secs.saturating_sub(timestamp_secs);
    if delta < SECONDS_PER_MINUTE {
        return String::from(tr!("git.git_blame.just_now"));
    }
    if delta < SECONDS_PER_HOUR {
        let minutes = delta / SECONDS_PER_MINUTE;
        return tr_n!("git.git_blame.minutes_ago", minutes);
    }
    if delta < SECONDS_PER_DAY {
        let hours = delta / SECONDS_PER_HOUR;
        return tr_n!("git.git_blame.hours_ago", hours);
    }
    if delta < SECONDS_PER_MONTH {
        let days = delta / SECONDS_PER_DAY;
        return tr_n!("git.git_blame.days_ago", days);
    }
    if delta < SECONDS_PER_YEAR {
        let months = delta / SECONDS_PER_MONTH;
        return tr_n!("git.git_blame.months_ago", months);
    }
    let years = delta / SECONDS_PER_YEAR;
    tr_n!("git.git_blame.years_ago", years)
}

/// Truncates `summary` to at most `max_chars` characters, appending `…` when trimmed.
pub(crate) fn truncate_summary(summary: &str, max_chars: usize) -> String {
    let trimmed = summary.trim();
    if max_chars == 0 {
        return String::new();
    }
    let mut chars = trimmed.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        let mut shortened: String = prefix.chars().take(max_chars.saturating_sub(1)).collect();
        while shortened.ends_with(' ') {
            shortened.pop();
        }
        shortened.push('…');
        shortened
    } else {
        prefix
    }
}

/// Formats a single line's blame metadata into a compact ghost-text label.
pub(crate) fn format_inline_blame(blame: LineBlame<'_>, now_secs: i64) -> String {
    match blame {
        LineBlame::Uncommitted => String::from(tr!("git.git_blame.you_uncommitted_changes")),
        LineBlame::Committed(commit) => {
            let author = commit.author.trim();
            let author_label = if author.is_empty() {
                tr!("git.git_blame.unknown")
            } else {
                author
            };
            let mut label = String::from(author_label);
            if commit.timestamp > 0 {
                label.push_str(", ");
                label.push_str(&format_relative_time(commit.timestamp, now_secs));
            }
            let summary = truncate_summary(&commit.summary, MAX_SUMMARY_CHARS);
            if !summary.is_empty() {
                label.push_str(" • ");
                label.push_str(&summary);
            }
            label
        }
    }
}

/// Current wall-clock timestamp in Unix seconds.
fn current_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|dur| i64::try_from(dur.as_secs()).ok())
        .unwrap_or(0)
}

/// Computes the horizontal origin and available width for the inline blame label.
///
/// Returns `None` when the line anchor lies outside the visible viewport or when there is not
/// enough horizontal space left before the right viewport edge.
fn blame_label_bounds(
    viewport: Bounds<Pixels>,
    anchor: Bounds<Pixels>,
    ui_scale: f32,
) -> Option<Bounds<Pixels>> {
    if anchor.origin.y < viewport.origin.y || anchor.bottom() > viewport.bottom() {
        return None;
    }
    if anchor.origin.x < viewport.origin.x {
        return None;
    }
    let gap = px(BLAME_GAP_PX * ui_scale);
    let x = anchor.origin.x + gap;
    let right_limit = viewport.right() - px(BLAME_RIGHT_PADDING_PX);
    let available_width = right_limit - x;
    if available_width < px(MIN_BLAME_WIDTH_PX) {
        return None;
    }
    Some(Bounds::new(
        point(x, anchor.origin.y),
        size(available_width, anchor.size.height),
    ))
}

/// Returns the byte offset of the visual end of `row`, excluding any trailing `\r`.
fn visual_line_end_offset(editor: &EditorState, row: usize) -> usize {
    let text = editor.text();
    let line_start = text.line_start_offset(row).min(text.len());
    let mut line_end = text.line_end_offset(row).min(text.len());
    if line_end > line_start && text.get_byte(line_end - 1) == Some(b'\r') {
        line_end -= 1;
    }
    line_end
}

/// How the inline blame setting changed between two configs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InlineBlameTransition {
    Enabled,
    Disabled,
    Unchanged,
}

const fn inline_blame_transition(was_enabled: bool, is_enabled: bool) -> InlineBlameTransition {
    match (was_enabled, is_enabled) {
        (false, true) => InlineBlameTransition::Enabled,
        (true, false) => InlineBlameTransition::Disabled,
        _ => InlineBlameTransition::Unchanged,
    }
}

impl CresoWorkspace {
    /// Toggles inline Git blame annotations, persists config, and refreshes open editors when
    /// turned on.
    pub(crate) fn toggle_inline_blame(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let was_enabled = self.config.git.inline_blame;
        self.config.git.inline_blame = !was_enabled;
        self.persist_config_async(cx);
        self.sync_inline_blame_setting(was_enabled, window, cx);
        cx.notify();
    }

    /// Brings open editors in line with the inline blame setting after it may have changed
    /// (toggle, Settings, or a sibling window's config): fetches blame for every open tab
    /// when it was turned on, and releases the cached blame when it was turned off.
    pub(crate) fn sync_inline_blame_setting(
        &mut self,
        was_enabled: bool,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        match inline_blame_transition(was_enabled, self.config.git.inline_blame) {
            InlineBlameTransition::Enabled => self.refresh_all_editor_blames(window, cx),
            InlineBlameTransition::Disabled => {
                for slot in self.editors.values_mut() {
                    slot.git_blame = None;
                }
            }
            InlineBlameTransition::Unchanged => {}
        }
    }

    /// Refreshes cached Git blame metadata for every currently open document.
    pub(crate) fn refresh_all_editor_blames(&self, window: &Window, cx: &Context<'_, Self>) {
        if !self.config.git.inline_blame {
            return;
        }
        let doc_ids: Vec<DocumentId> = self.tabs.documents().iter().map(Document::id).collect();
        for doc_id in doc_ids {
            self.refresh_editor_blame_async(doc_id, window, cx);
        }
    }

    /// Asynchronously fetches `HEAD` text + `git blame --porcelain` for `doc_id`.
    pub(crate) fn refresh_editor_blame_async(
        &self,
        doc_id: DocumentId,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        if !self.config.git.inline_blame {
            return;
        }
        let Some(doc) = self.tabs.document(doc_id) else {
            return;
        };
        if doc.text_byte_len() > MAX_BLAME_FILE_BYTES {
            return;
        }
        let Some(path) = doc.path() else {
            return;
        };
        let doc_path = path.to_path_buf();
        let Some(repo) = self.git_repo_for_file_path(path) else {
            return;
        };
        let Some(rel_path) = repo.relative_path(path) else {
            return;
        };
        let Some(slot) = self.editors.get(&doc_id) else {
            return;
        };
        let current_rope = slot.state.read(cx).text().clone();
        let existing_head = slot.head_text.clone();
        let target_revision = slot.revision;
        let encoding = doc.encoding();

        cx.spawn_in(window, async move |this, cx| {
            let doc_path_bg = doc_path.clone();
            let fetched = cx
                .background_executor()
                .spawn(async move {
                    let unread = |err: &creso_git::GitError| {
                        tracing::debug!(%err, "Could not load the blame of a file");
                    };
                    let head_bytes = repo
                        .head_file_bytes(&rel_path)
                        .inspect_err(unread)
                        .ok()
                        .flatten()?;
                    if head_bytes.len() > MAX_BLAME_FILE_BYTES {
                        return None;
                    }
                    let head_text = encoding.decode_lossy(&head_bytes);
                    let head_blame = repo
                        .blame_head_file(&rel_path)
                        .inspect_err(unread)
                        .ok()
                        .flatten()?;
                    let shared_head: Arc<str> = match existing_head {
                        Some(existing) if *existing == *head_text => existing,
                        _ => Arc::<str>::from(head_text),
                    };
                    let current_text = current_rope.to_string();
                    let cache =
                        EditorBlameCache::new(doc_path_bg, shared_head, head_blame, &current_text);
                    Some(cache)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                let path_matches = ws
                    .tabs
                    .document(doc_id)
                    .and_then(Document::path)
                    .is_some_and(|p| p == doc_path);
                // Blame turned off while this fetch ran: drop the stale result.
                if !path_matches || !ws.config.git.inline_blame {
                    return;
                }

                let needs_remap = if let Some(slot) = ws.editors.get_mut(&doc_id) {
                    if let Some(cache) = fetched {
                        if slot.head_text.is_none() {
                            slot.head_text = Some(Arc::clone(cache.head_text()));
                        }
                        slot.git_blame = Some(cache);
                        let stale = slot.revision != target_revision;
                        cx.notify();
                        stale
                    } else {
                        if slot.git_blame.take().is_some() {
                            cx.notify();
                        }
                        false
                    }
                } else {
                    false
                };
                if needs_remap && let Some(slot) = ws.editors.get(&doc_id) {
                    let text = slot.state.read(cx).text().clone();
                    ws.schedule_editor_analysis(
                        doc_id,
                        text,
                        std::time::Duration::ZERO,
                        window,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    /// Renders the dimmed inline Git blame label at the end of the active cursor line.
    pub(crate) fn render_inline_blame(
        &self,
        pane_id: PaneId,
        doc_id: DocumentId,
        cx: &RenderCx<'_>,
    ) -> Option<AnyElement> {
        if !self.config.git.inline_blame || self.layout.focused_pane() != pane_id {
            return None;
        }
        let doc_path = self.tabs.document(doc_id).and_then(Document::path)?;
        let slot = self.editors.get(&doc_id)?;
        let cache = slot.git_blame.as_ref()?;
        if !cache.matches_doc_path(doc_path) {
            return None;
        }

        let workspace = cx.weak_entity();
        let font_size = self.config.font_size;
        let ui_scale = self.config.ui_scale;
        Some(
            canvas(
                move |bounds, window, cx| {
                    let entity = workspace.upgrade()?;
                    let ws = entity.read(cx);
                    let slot = ws.editors.get(&doc_id)?;
                    let cache = slot.git_blame.as_ref()?;
                    let editor = slot.state.read(cx);
                    let text = editor.text();
                    let cursor = editor.cursor().min(text.len());
                    let row = text.offset_to_point(cursor).row;
                    let line_blame = cache.line(row)?;
                    let line_end = visual_line_end_offset(editor, row);
                    let anchor = editor.range_to_bounds(&(line_end..line_end))?;
                    let viewport = bounds.intersect(&editor.input_bounds());
                    let label_bounds = blame_label_bounds(viewport, anchor, ui_scale)?;
                    let label = format_inline_blame(line_blame, current_unix_secs());
                    let color = cx.theme().muted_foreground.opacity(0.6);
                    let label_size = px((font_size * ui_scale * 0.9).max(10.0));

                    let mut element = div()
                        .flex()
                        .items_center()
                        .w(label_bounds.size.width)
                        .h(label_bounds.size.height)
                        .overflow_hidden()
                        .child(
                            div()
                                .min_w(px(0.0))
                                .w_full()
                                .truncate()
                                .text_size(label_size)
                                .text_color(color)
                                .child(label),
                        )
                        .into_any_element();
                    element.layout_as_root(
                        size(
                            AvailableSpace::Definite(label_bounds.size.width),
                            AvailableSpace::Definite(label_bounds.size.height),
                        ),
                        window,
                        cx,
                    );
                    element.prepaint_at(label_bounds.origin, window, cx);
                    Some(element)
                },
                |_, element, window, cx| {
                    if let Some(mut element) = element {
                        element.paint(window, cx);
                    }
                },
            )
            .absolute()
            .inset_0()
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests;
