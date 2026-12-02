//! Inline Git blame annotations shown at the end of the active cursor line.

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

/// Skip running `git blame` on unusually large tracked files (2 MiB).
const MAX_BLAME_FILE_BYTES: usize = 2 * 1024 * 1024;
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
    repo_root: PathBuf,
    rel_path: String,
    head_text: Arc<str>,
    head_blame: FileBlame,
    mapped: FileBlame,
}

impl EditorBlameCache {
    /// Creates a new blame cache and maps it onto `current_text`.
    pub(crate) fn new(
        repo_root: PathBuf,
        rel_path: String,
        head_text: impl Into<Arc<str>>,
        head_blame: FileBlame,
        current_text: &str,
    ) -> Self {
        let head_text: Arc<str> = head_text.into();
        let mapped = head_blame.remap_to_text(&head_text, current_text);
        Self {
            repo_root,
            rel_path,
            head_text,
            head_blame,
            mapped,
        }
    }

    /// Recomputes the working-buffer line mapping after an in-memory edit.
    #[cfg(test)]
    pub(crate) fn remap(&mut self, current_text: &str) {
        self.mapped = self.head_blame.remap_to_text(&self.head_text, current_text);
    }

    /// Returns shared `HEAD` text and `HEAD` blame snapshot for background remapping.
    pub(crate) fn head_snapshot(&self) -> (Arc<str>, FileBlame) {
        (Arc::clone(&self.head_text), self.head_blame.clone())
    }

    /// Applies a line-remapped [`FileBlame`] computed on a background thread.
    pub(crate) fn apply_remapped(&mut self, mapped: FileBlame) {
        self.mapped = mapped;
    }

    /// Shared `HEAD` text allocation backing this cache.
    pub(crate) const fn head_text(&self) -> &Arc<str> {
        &self.head_text
    }

    /// Returns `true` when this cache belongs to `repo_root` and `rel_path`.
    pub(crate) fn matches_repo(&self, repo_root: &Path) -> bool {
        self.repo_root == repo_root
    }

    /// Returns `true` when this cache matches `repo_root` and repository-relative `rel_path`.
    #[cfg(test)]
    pub(crate) fn matches_file(&self, repo_root: &Path, rel_path: &str) -> bool {
        self.repo_root == repo_root && self.rel_path == rel_path
    }

    /// Returns the blame provenance for a 0-based line in the current buffer.
    pub(crate) fn line(&self, zero_based_line: usize) -> Option<LineBlame<'_>> {
        self.mapped.line(zero_based_line)
    }

    /// Repository-relative path this cache was fetched for.
    pub(crate) fn rel_path(&self) -> &str {
        &self.rel_path
    }
}

/// Formats a Unix timestamp relative to `now_secs` (for example `"3 days ago"`).
pub(crate) fn format_relative_time(timestamp_secs: i64, now_secs: i64) -> String {
    let delta = now_secs.saturating_sub(timestamp_secs);
    if delta < SECONDS_PER_MINUTE {
        return String::from("just now");
    }
    if delta < SECONDS_PER_HOUR {
        let minutes = delta / SECONDS_PER_MINUTE;
        return format_unit(minutes, "minute");
    }
    if delta < SECONDS_PER_DAY {
        let hours = delta / SECONDS_PER_HOUR;
        return format_unit(hours, "hour");
    }
    if delta < SECONDS_PER_MONTH {
        let days = delta / SECONDS_PER_DAY;
        return format_unit(days, "day");
    }
    if delta < SECONDS_PER_YEAR {
        let months = delta / SECONDS_PER_MONTH;
        return format_unit(months, "month");
    }
    let years = delta / SECONDS_PER_YEAR;
    format_unit(years, "year")
}

fn format_unit(count: i64, singular: &str) -> String {
    if count == 1 {
        format!("1 {singular} ago")
    } else {
        format!("{count} {singular}s ago")
    }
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
        LineBlame::Uncommitted => String::from("You, Uncommitted changes"),
        LineBlame::Committed(commit) => {
            let author = commit.author.trim();
            let author_label = if author.is_empty() { "Unknown" } else { author };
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

impl CresoWorkspace {
    /// Toggles inline Git blame annotations, persists config, and refreshes open editors when
    /// turned on.
    pub(crate) fn toggle_inline_blame(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.config.git.inline_blame = !self.config.git.inline_blame;
        self.persist_config_async(cx);
        if self.config.git.inline_blame {
            self.refresh_all_editor_blames(window, cx);
        }
        cx.notify();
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
        let Some(path) = self.tabs.document(doc_id).and_then(Document::path) else {
            return;
        };
        let Some(repo) = self.git_repo_for_file_path(path) else {
            return;
        };
        let Some(rel_path) = repo.relative_path(path) else {
            return;
        };
        let repo_root = repo.root().to_path_buf();

        cx.spawn_in(window, async move |this, cx| {
            let rel_for_git = rel_path.clone();
            let fetched = cx
                .background_executor()
                .spawn(async move {
                    let head_text = repo.head_file_content(&rel_for_git).ok().flatten()?;
                    if head_text.len() > MAX_BLAME_FILE_BYTES {
                        return None;
                    }
                    let head_blame = repo.blame_head_file(&rel_for_git).ok().flatten()?;
                    Some((head_text, head_blame))
                })
                .await;

            let _ = this.update(cx, |ws, cx| {
                let active_repo = ws.git_repo_for_root(&repo_root);
                let path_matches = active_repo.as_ref().is_some_and(|active| {
                    ws.tabs
                        .document(doc_id)
                        .and_then(Document::path)
                        .and_then(|p| active.relative_path(p))
                        .is_some_and(|active_rel| active_rel == rel_path)
                });

                if !path_matches {
                    return;
                }

                let current_text = ws
                    .editors
                    .get(&doc_id)
                    .map(|slot| slot.state.read(cx).value().to_string());

                if let (Some(slot), Some(current_text)) =
                    (ws.editors.get_mut(&doc_id), current_text)
                {
                    slot.git_blame = fetched.map(|(head_text, head_blame)| {
                        let shared_head: Arc<str> = match slot.head_text.as_ref() {
                            Some(existing) if existing.as_ref() == head_text => {
                                Arc::clone(existing)
                            }
                            _ => {
                                let arc = Arc::<str>::from(head_text);
                                if slot.head_text.is_none() {
                                    slot.head_text = Some(Arc::clone(&arc));
                                }
                                arc
                            }
                        };
                        EditorBlameCache::new(
                            repo_root,
                            rel_path,
                            shared_head,
                            head_blame,
                            &current_text,
                        )
                    });
                    cx.notify();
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
        cx: &Context<'_, Self>,
    ) -> Option<AnyElement> {
        if !self.config.git.inline_blame || self.layout.focused_pane() != pane_id {
            return None;
        }
        let doc_path = self.tabs.document(doc_id).and_then(Document::path)?;
        let repo = self.git_repo_for_file_path(doc_path)?;
        let repo_root = repo.root().to_path_buf();
        let slot = self.editors.get(&doc_id)?;
        let cache = slot.git_blame.as_ref()?;
        if !cache.matches_repo(&repo_root) {
            return None;
        }
        let current_rel = repo.relative_path(doc_path)?;
        if cache.rel_path() != current_rel {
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
mod tests {
    use std::path::PathBuf;

    use creso_git::{BlameCommit, LineBlame, parse_blame_porcelain};
    use gpui_kit::{Bounds, point, px, size};

    use super::{
        EditorBlameCache, blame_label_bounds, format_inline_blame, format_relative_time,
        truncate_summary,
    };

    #[test]
    fn formats_relative_times_across_all_ranges() {
        let now = 1_700_000_000;
        assert_eq!(format_relative_time(now + 10, now), "just now");
        assert_eq!(format_relative_time(now, now), "just now");
        assert_eq!(format_relative_time(now - 59, now), "just now");
        assert_eq!(format_relative_time(now - 60, now), "1 minute ago");
        assert_eq!(format_relative_time(now - 180, now), "3 minutes ago");
        assert_eq!(format_relative_time(now - 3_600, now), "1 hour ago");
        assert_eq!(format_relative_time(now - 5 * 3_600, now), "5 hours ago");
        assert_eq!(format_relative_time(now - 86_400, now), "1 day ago");
        assert_eq!(format_relative_time(now - 4 * 86_400, now), "4 days ago");
        assert_eq!(format_relative_time(now - 30 * 86_400, now), "1 month ago");
        assert_eq!(format_relative_time(now - 90 * 86_400, now), "3 months ago");
        assert_eq!(format_relative_time(now - 365 * 86_400, now), "1 year ago");
        assert_eq!(format_relative_time(now - 800 * 86_400, now), "2 years ago");
    }

    #[test]
    fn truncates_long_commit_summaries_cleanly() {
        assert_eq!(truncate_summary("  short msg  ", 20), "short msg");
        assert_eq!(truncate_summary("hello world", 8), "hello w…");
        assert_eq!(truncate_summary("hello   world", 8), "hello…");
    }

    #[test]
    fn formats_committed_and_uncommitted_inline_blame() {
        let now = 1_700_000_000;
        assert_eq!(
            format_inline_blame(LineBlame::Uncommitted, now),
            "You, Uncommitted changes"
        );

        let commit = BlameCommit {
            hash: "a".repeat(40),
            short_hash: String::from("aaaaaaa"),
            author: String::from("Ada Lovelace"),
            timestamp: now - 3 * 86_400,
            summary: String::from("Add inline Git blame"),
        };
        assert_eq!(
            format_inline_blame(LineBlame::Committed(&commit), now),
            "Ada Lovelace, 3 days ago • Add inline Git blame"
        );

        let minimal = BlameCommit {
            hash: "b".repeat(40),
            short_hash: String::from("bbbbbbb"),
            author: String::new(),
            timestamp: 0,
            summary: String::new(),
        };
        assert_eq!(
            format_inline_blame(LineBlame::Committed(&minimal), now),
            "Unknown"
        );
    }

    #[test]
    fn blame_cache_remaps_live_edits_and_checks_identity() {
        let raw = "\
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa 1 1 1
author Alice
author-time 1700000000
summary Line one
filename src/lib.rs
\tone
bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb 2 2 1
author Bob
author-time 1700000000
summary Line two
filename src/lib.rs
\ttwo
";
        let head_blame = parse_blame_porcelain(raw.as_bytes());
        let mut cache = EditorBlameCache::new(
            PathBuf::from("/repo"),
            String::from("src/lib.rs"),
            String::from("one\ntwo\n"),
            head_blame,
            "one\ntwo\n",
        );
        assert!(cache.matches_file(PathBuf::from("/repo").as_path(), "src/lib.rs"));
        assert!(!cache.matches_file(PathBuf::from("/other").as_path(), "src/lib.rs"));
        assert!(matches!(cache.line(0), Some(LineBlame::Committed(_))));

        cache.remap("inserted\none\ntwo\n");
        assert_eq!(cache.line(0), Some(LineBlame::Uncommitted));
        assert!(matches!(cache.line(1), Some(LineBlame::Committed(_))));
    }

    #[test]
    fn blame_label_bounds_clips_outside_viewport_or_narrow_tail() {
        let viewport = Bounds::new(point(px(40.0), px(20.0)), size(px(400.0), px(200.0)));

        // Normal line inside viewport.
        let anchor = Bounds::new(point(px(120.0), px(60.0)), size(px(0.0), px(18.0)));
        let placed = blame_label_bounds(viewport, anchor, 1.0);
        assert!(placed.is_some());

        // Line scrolled above viewport -> hidden.
        let above = Bounds::new(point(px(120.0), px(10.0)), size(px(0.0), px(18.0)));
        assert!(blame_label_bounds(viewport, above, 1.0).is_none());

        // Line reaching right edge of viewport -> hidden so nothing overlaps scrollbar.
        let near_edge = Bounds::new(point(px(410.0), px(60.0)), size(px(0.0), px(18.0)));
        assert!(blame_label_bounds(viewport, near_edge, 1.0).is_none());

        // Anchor scrolled off to the left -> hidden so nothing draws over the gutter.
        let left_of_view = Bounds::new(point(px(20.0), px(60.0)), size(px(0.0), px(18.0)));
        assert!(blame_label_bounds(viewport, left_of_view, 1.0).is_none());
    }
}
