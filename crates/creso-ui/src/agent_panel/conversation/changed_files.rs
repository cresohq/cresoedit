//! Collapsible per-chat "Changed files" bar backed by live Git numstat and the center diff viewer.

use crate::agent_panel::{AgentPanelView, surface::AgentPanelEvent};
use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use creso_git::{FileChangeKind, FileDiffStat, GitRepo};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
    tooltip::Tooltip,
};
use gpui_kit::{
    App, Context, Div, FontWeight, Hsla, InteractiveElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::agent_panel::AgentSessionRef;
use crate::workspace::CresoWorkspace;

/// Cached Git line-delta stats for one chat's edited files.
#[derive(Default)]
pub(crate) struct ChatFileStatsCache {
    pub(crate) fingerprint: u64,
    pub(crate) git_epoch: u64,
    pub(crate) in_flight: bool,
    refresh_pending: bool,
    pub(crate) stats: BTreeMap<PathBuf, FileDiffStat>,
}

impl ChatFileStatsCache {
    fn begin_refresh(
        &mut self,
        force: bool,
        fingerprint: u64,
        git_epoch: u64,
        no_files: bool,
    ) -> bool {
        if self.in_flight {
            self.refresh_pending = true;
            return false;
        }
        if no_files {
            self.fingerprint = fingerprint;
            self.git_epoch = git_epoch;
            self.stats.clear();
            return false;
        }
        if !force && self.fingerprint == fingerprint && self.git_epoch == git_epoch {
            return false;
        }
        self.in_flight = true;
        true
    }
}

/// Which center diff mode should open when clicking a changed file in a chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChatDiffOpenMode {
    Conflict,
    Untracked,
    Unstaged,
    Staged,
}

/// Pure view-model for one row inside the chat changed-files list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChatChangedFileRow {
    pub(crate) path: PathBuf,
    pub(crate) file_name: String,
    pub(crate) dir_hint: Option<String>,
    pub(crate) stat: Option<FileDiffStat>,
}

/// Pure summary model rendered by the collapsible changed-files strip above the composer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChatChangedFilesSummary {
    pub(crate) total_files: usize,
    pub(crate) total_additions: usize,
    pub(crate) total_deletions: usize,
    pub(crate) has_line_counts: bool,
    pub(crate) rows: Vec<ChatChangedFileRow>,
}

/// Computes a deterministic fingerprint over a chat's deduplicated edited-file list.
#[must_use]
pub(crate) fn chat_edited_files_fingerprint(files: &[PathBuf]) -> u64 {
    let mut hasher = DefaultHasher::new();
    files.len().hash(&mut hasher);
    for path in files {
        path.hash(&mut hasher);
    }
    hasher.finish()
}

/// Builds the display rows and aggregate `+additions / -deletions` counts for a chat.
#[must_use]
pub(crate) fn build_chat_changed_files_summary(
    files: &[PathBuf],
    stats: &BTreeMap<PathBuf, FileDiffStat>,
) -> ChatChangedFilesSummary {
    let mut total_additions = 0usize;
    let mut total_deletions = 0usize;
    let mut has_line_counts = false;
    let mut rows = Vec::with_capacity(files.len());

    for path in files {
        let stat = stats.get(path).copied();
        if let Some(stat) = stat
            && !stat.is_binary
            && (stat.additions > 0 || stat.deletions > 0)
        {
            total_additions = total_additions.saturating_add(stat.additions);
            total_deletions = total_deletions.saturating_add(stat.deletions);
            has_line_counts = true;
        }
        let (file_name, dir_hint) = split_display_path(path);
        rows.push(ChatChangedFileRow {
            path: path.clone(),
            file_name,
            dir_hint,
            stat,
        });
    }

    ChatChangedFilesSummary {
        total_files: files.len(),
        total_additions,
        total_deletions,
        has_line_counts,
        rows,
    }
}

/// Formats the header label (`"1 file changed"` / `"N files changed"`).
#[must_use]
pub(crate) fn header_file_count_label(count: usize) -> String {
    if count == 1 {
        String::from("1 file changed")
    } else {
        format!("{count} files changed")
    }
}

/// Chooses the appropriate center diff mode for a file's Git status.
#[must_use]
pub(crate) const fn diff_open_mode_for_stat(stat: FileDiffStat) -> ChatDiffOpenMode {
    if matches!(stat.kind, FileChangeKind::Conflicted) {
        ChatDiffOpenMode::Conflict
    } else if matches!(stat.kind, FileChangeKind::Untracked) {
        ChatDiffOpenMode::Untracked
    } else if stat.has_unstaged {
        ChatDiffOpenMode::Unstaged
    } else {
        ChatDiffOpenMode::Staged
    }
}

/// Splits a relative or absolute path into `(file_name, optional_parent_dir)` for compact rows.
#[must_use]
pub(crate) fn split_display_path(path: &Path) -> (String, Option<String>) {
    let file_name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let dir_hint = path
        .parent()
        .map(|parent| parent.to_string_lossy().replace('\\', "/"))
        .filter(|dir| !dir.is_empty() && dir != ".");
    (file_name, dir_hint)
}

fn change_kind_color(kind: FileChangeKind, cx: &App) -> Hsla {
    let theme = cx.theme();
    match kind {
        FileChangeKind::Added | FileChangeKind::Untracked => theme.success,
        FileChangeKind::Deleted => theme.danger,
        FileChangeKind::Conflicted => theme.warning,
        FileChangeKind::Modified | FileChangeKind::Renamed | FileChangeKind::Copied => theme.info,
    }
}

fn render_line_delta(additions: usize, deletions: usize, is_binary: bool, cx: &App) -> Option<Div> {
    let theme = cx.theme();
    if is_binary {
        return Some(
            div()
                .flex_shrink_0()
                .text_xs()
                .font_family(theme.mono_font_family.clone())
                .text_color(theme.muted_foreground)
                .child("bin"),
        );
    }
    if additions == 0 && deletions == 0 {
        return None;
    }
    let mut row = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .text_xs()
        .font_family(theme.mono_font_family.clone());
    if additions > 0 {
        row = row.child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.success)
                .child(format!("+{additions}")),
        );
    }
    if deletions > 0 {
        row = row.child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.danger)
                .child(format!("-{deletions}")),
        );
    }
    Some(row)
}

impl AgentPanelView {
    /// Renders the collapsible "Changed files" strip directly above the composer when this chat
    /// has edited at least one file.
    pub(super) fn render_changed_files_strip(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let edited_files = session.state.edited_files();
        if edited_files.is_empty() {
            return None;
        }

        let summary =
            build_chat_changed_files_summary(&edited_files, &session.ui.changed_files_stats.stats);
        let theme = cx.theme();
        let local_id = session.state.local_id;
        let expanded = session.ui.changed_files_expanded;
        let label = header_file_count_label(summary.total_files);

        let mut header_right = div().flex().flex_shrink_0().items_center().gap_1p5();
        if summary.has_line_counts
            && let Some(delta) =
                render_line_delta(summary.total_additions, summary.total_deletions, false, cx)
        {
            header_right = header_right.child(delta);
        }
        header_right = header_right.child(
            Icon::new(if expanded {
                LucideIcon::ChevronDown
            } else {
                LucideIcon::ChevronRight
            })
            .xsmall()
            .text_color(theme.muted_foreground),
        );

        let mut box_div = div()
            .flex()
            .flex_col()
            .min_w_0()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.secondary.opacity(0.35))
            .p_0p5()
            .child(self.render_changed_files_header(local_id, expanded, label, header_right, cx));

        if !expanded {
            return Some(box_div);
        }

        let mut list = div()
            .id(("chat-changed-files-list", local_id))
            .flex()
            .flex_col()
            .min_w_0()
            .max_h(px(180.0))
            .overflow_y_scroll()
            .mt_0p5()
            .pt_0p5()
            .gap_0p5()
            .border_t_1()
            .border_color(theme.border);

        for (index, row) in summary.rows.into_iter().enumerate() {
            list = list.child(Self::render_changed_file_row(local_id, index, row, cx));
        }

        box_div = box_div.child(list);
        Some(box_div)
    }

    fn render_changed_files_header(
        &self,
        local_id: u64,
        expanded: bool,
        label: String,
        header_right: Div,
        cx: &Context<'_, Self>,
    ) -> Button {
        let theme = cx.theme();
        Button::new(("chat-changed-files-toggle", local_id))
            .small()
            .ghost()
            .w_full()
            .aria_expanded(expanded)
            .accessibility_label(label.clone())
            .on_click(self.workspace_listener(move |this, _, window, cx| {
                let now_expanded = this
                    .update_agent_ui(local_id, cx, |ui| {
                        ui.changed_files_expanded = !ui.changed_files_expanded;
                        ui.changed_files_expanded
                    })
                    .unwrap_or(false);
                if now_expanded {
                    this.refresh_active_chat_changed_files_stats(true, window, cx);
                }
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .child(
                        Icon::new(LucideIcon::FileCode)
                            .xsmall()
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(label),
                    )
                    .child(header_right),
            )
    }

    fn render_changed_file_row(
        local_id: u64,
        index: usize,
        row: ChatChangedFileRow,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let hover_bg = theme.secondary_hover;
        let (badge, badge_color) = row.stat.map_or(("•", theme.muted_foreground), |stat| {
            (stat.kind.badge(), change_kind_color(stat.kind, cx))
        });
        let diff_path = row.path.clone();
        let editor_path = row.path.clone();
        let tooltip_text = if row.stat.is_some() {
            format!("{} — click to view Git diff", row.path.display())
        } else {
            format!(
                "{} — no uncommitted Git diff, click to open file",
                row.path.display()
            )
        };
        let row_id = local_id
            .wrapping_mul(10_000)
            .wrapping_add(u64::try_from(index).unwrap_or(u64::MAX));

        let mut main_btn = div()
            .id(("chat-changed-file-row", row_id))
            .flex()
            .flex_1()
            .min_w_0()
            .h_6()
            .px_1p5()
            .gap_1p5()
            .items_center()
            .rounded_sm()
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(AgentPanelEvent::OpenGitDiff(diff_path.clone()));
            }))
            .child(
                div()
                    .w(px(12.0))
                    .flex_shrink_0()
                    .text_center()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(badge_color)
                    .child(badge),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_shrink_0()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.foreground)
                    .child(row.file_name),
            )
            .child(row.dir_hint.map_or_else(
                || div().flex_1(),
                |dir_hint| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(dir_hint)
                },
            ));

        if let Some(stat) = row.stat
            && let Some(delta) =
                render_line_delta(stat.additions, stat.deletions, stat.is_binary, cx)
        {
            main_btn = main_btn.child(delta);
        }

        div()
            .flex()
            .items_center()
            .min_w_0()
            .gap_0p5()
            .child(main_btn)
            .child(
                Button::new(("chat-changed-file-open", row_id))
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::FileText).xsmall())
                    .tooltip("Open file in editor")
                    .accessibility_label("Open file in editor")
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(AgentPanelEvent::OpenFile(editor_path.clone()));
                    })),
            )
    }
}

impl CresoWorkspace {
    /// Marks all chat changed-file Git stats stale and refreshes the currently visible chat.
    pub(crate) fn bump_chat_changed_files_stats(
        &self,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.update_agent_state(cx, |agents| {
            agents.git_stats_epoch = agents.git_stats_epoch.saturating_add(1);
        });
        self.refresh_active_chat_changed_files_stats(false, window, cx);
    }

    /// Refreshes Git numstat counts for the currently selected agent chat on the background executor.
    pub(crate) fn refresh_active_chat_changed_files_stats(
        &self,
        force: bool,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(local_id) = self.active_agent_session_id(cx) else {
            return;
        };
        let Some((chat_id, edited_files)) = self
            .agent_session(local_id, cx)
            .map(|session| (session.chat_id.clone(), session.edited_files()))
        else {
            return;
        };

        let fingerprint = chat_edited_files_fingerprint(&edited_files);
        let git_epoch = self.agent_state(cx).git_stats_epoch;

        let needs_refresh = self.update_agent_state(cx, |agents| {
            let stats = &mut agents.ui_for_chat_mut(&chat_id).changed_files_stats;
            stats.begin_refresh(force, fingerprint, git_epoch, edited_files.is_empty())
        });
        if !needs_refresh {
            return;
        }

        let canonical_cwd = self.bound_agent_cwd(cx);
        let mut by_repo: BTreeMap<PathBuf, (GitRepo, Vec<(PathBuf, String)>)> = BTreeMap::new();
        for chat_path in &edited_files {
            let abs = if chat_path.is_absolute() {
                chat_path.clone()
            } else {
                canonical_cwd.join(chat_path)
            };
            if let Some(repo) = self.git_repo_for_file_path(&abs)
                && let Some(rel) = repo.relative_path(&abs)
            {
                let root = repo.root().to_path_buf();
                by_repo
                    .entry(root)
                    .or_insert_with(|| (repo, Vec::new()))
                    .1
                    .push((chat_path.clone(), rel));
            }
        }

        if by_repo.is_empty() {
            self.update_agent_state(cx, |agents| {
                let stats = &mut agents.ui_for_chat_mut(&chat_id).changed_files_stats;
                stats.in_flight = false;
                stats.fingerprint = fingerprint;
                stats.git_epoch = git_epoch;
                stats.stats.clear();
            });
            return;
        }

        let jobs: Vec<(GitRepo, Vec<(PathBuf, String)>)> = by_repo.into_values().collect();
        let panel = self.agent_panel.downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let computed = cx
                .background_executor()
                .spawn(async move {
                    let mut out: BTreeMap<PathBuf, FileDiffStat> = BTreeMap::new();
                    for (repo, entries) in jobs {
                        let rels: Vec<String> =
                            entries.iter().map(|(_, rel)| rel.clone()).collect();
                        if let Ok(repo_stats) = repo.path_diff_stats(&rels) {
                            for (chat_path, rel) in entries {
                                if let Some(stat) = repo_stats.get(&rel).copied() {
                                    out.insert(chat_path, stat);
                                }
                            }
                        }
                    }
                    out
                })
                .await;

            let _ = cx.update(|_, app_cx| {
                app_cx.defer(move |app_cx| {
                    let _ = panel.update(app_cx, |panel, cx| {
                        let same_workspace = panel.is_attached_to(&canonical_cwd);
                        let Some(ui) = panel.state.ui_by_chat.get_mut(&chat_id) else {
                            return;
                        };
                        let stats = &mut ui.changed_files_stats;
                        stats.in_flight = false;
                        let refresh_pending = std::mem::take(&mut stats.refresh_pending);
                        if same_workspace {
                            stats.fingerprint = fingerprint;
                            stats.git_epoch = git_epoch;
                            stats.stats = computed;
                            cx.notify();
                            if refresh_pending {
                                cx.emit(AgentPanelEvent::RefreshChangedFiles);
                            }
                        }
                    });
                });
            });
        })
        .detach();
    }

    /// Opens the center Git diff viewer for an edited file from a chat (or falls back to opening
    /// the file in the editor when there is no uncommitted Git diff).
    pub(crate) fn open_agent_edited_file_diff(
        &mut self,
        path: PathBuf,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.agent_fullscreen_open {
            self.agent_fullscreen_open = false;
            self.config.agent_dock_visible = true;
            cx.notify();
        }

        let canonical_cwd = self.bound_agent_cwd(cx);
        let abs_path = if path.is_absolute() {
            path.clone()
        } else {
            canonical_cwd.join(&path)
        };
        let Some(repo) = self.git_repo_for_file_path(&abs_path) else {
            self.open_agent_linked_path(path, None, window, cx);
            return;
        };
        let Some(rel_path) = repo.relative_path(&abs_path) else {
            self.open_agent_linked_path(path, None, window, cx);
            return;
        };

        let repo_root = repo.root().to_path_buf();
        let active_chat_id = self.agent_state(cx).active_chat_id.clone();
        let rel_for_git = rel_path.clone();
        let chat_path = path.clone();

        cx.spawn_in(window, async move |this, cx| {
            let stat = cx
                .background_executor()
                .spawn(async move {
                    repo.path_diff_stats(std::slice::from_ref(&rel_for_git))
                        .ok()
                        .and_then(|map| map.get(&rel_for_git).copied())
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if let Some(chat_id) = active_chat_id.as_deref() {
                    ws.update_agent_state(cx, |agents| {
                        let ui = agents.ui_for_chat_mut(chat_id);
                        if let Some(fresh) = stat {
                            ui.changed_files_stats
                                .stats
                                .insert(chat_path.clone(), fresh);
                        } else {
                            ui.changed_files_stats.stats.remove(&chat_path);
                        }
                    });
                }

                match stat.map(diff_open_mode_for_stat) {
                    Some(ChatDiffOpenMode::Conflict) => {
                        ws.git_open_conflict_async(repo_root, rel_path, window, cx);
                    }
                    Some(ChatDiffOpenMode::Untracked) => {
                        ws.git_open_diff_async(repo_root, rel_path, false, true, window, cx);
                    }
                    Some(ChatDiffOpenMode::Unstaged) => {
                        ws.git_open_diff_async(repo_root, rel_path, false, false, window, cx);
                    }
                    Some(ChatDiffOpenMode::Staged) => {
                        ws.git_open_diff_async(repo_root, rel_path, true, false, window, cx);
                    }
                    None => {
                        ws.open_agent_linked_path(path, None, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens an edited chat file directly in the editor, leaving fullscreen mode if active.
    pub(crate) fn open_agent_edited_file_in_editor(
        &mut self,
        path: PathBuf,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.agent_fullscreen_open {
            self.agent_fullscreen_open = false;
            self.config.agent_dock_visible = true;
            cx.notify();
        }
        self.open_agent_linked_path(path, None, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queues_a_stats_refresh_while_a_previous_request_is_running() {
        let mut stats = ChatFileStatsCache::default();
        assert!(stats.begin_refresh(false, 1, 0, false));
        assert!(!stats.begin_refresh(false, 2, 1, false));
        assert!(stats.refresh_pending);
    }

    #[test]
    fn builds_summary_totals_and_display_paths() {
        let files = vec![
            PathBuf::from("Cargo.toml"),
            PathBuf::from("crates/creso-ui/src/app.rs"),
            PathBuf::from("assets/icon.png"),
        ];
        let mut stats = BTreeMap::new();
        stats.insert(
            PathBuf::from("Cargo.toml"),
            FileDiffStat {
                kind: FileChangeKind::Modified,
                additions: 4,
                deletions: 1,
                is_binary: false,
                has_unstaged: true,
                has_staged: false,
            },
        );
        stats.insert(
            PathBuf::from("crates/creso-ui/src/app.rs"),
            FileDiffStat {
                kind: FileChangeKind::Untracked,
                additions: 20,
                deletions: 0,
                is_binary: false,
                has_unstaged: false,
                has_staged: false,
            },
        );
        stats.insert(
            PathBuf::from("assets/icon.png"),
            FileDiffStat {
                kind: FileChangeKind::Added,
                additions: 0,
                deletions: 0,
                is_binary: true,
                has_unstaged: false,
                has_staged: true,
            },
        );

        let summary = build_chat_changed_files_summary(&files, &stats);
        assert_eq!(summary.total_files, 3);
        assert_eq!(summary.total_additions, 24);
        assert_eq!(summary.total_deletions, 1);
        assert!(summary.has_line_counts);
        assert_eq!(
            summary.rows.first().map(|r| r.file_name.as_str()),
            Some("Cargo.toml")
        );
        assert_eq!(
            summary.rows.first().and_then(|r| r.dir_hint.as_deref()),
            None
        );
        assert_eq!(
            summary.rows.get(1).map(|r| r.file_name.as_str()),
            Some("app.rs")
        );
        assert_eq!(
            summary.rows.get(1).and_then(|r| r.dir_hint.as_deref()),
            Some("crates/creso-ui/src")
        );
    }

    #[test]
    fn selects_expected_diff_open_mode_and_header_pluralization() {
        assert_eq!(header_file_count_label(1), "1 file changed");
        assert_eq!(header_file_count_label(5), "5 files changed");

        let base = FileDiffStat {
            kind: FileChangeKind::Modified,
            additions: 1,
            deletions: 1,
            is_binary: false,
            has_unstaged: true,
            has_staged: true,
        };
        assert_eq!(diff_open_mode_for_stat(base), ChatDiffOpenMode::Unstaged);
        assert_eq!(
            diff_open_mode_for_stat(FileDiffStat {
                has_unstaged: false,
                ..base
            }),
            ChatDiffOpenMode::Staged
        );
        assert_eq!(
            diff_open_mode_for_stat(FileDiffStat {
                kind: FileChangeKind::Untracked,
                ..base
            }),
            ChatDiffOpenMode::Untracked
        );
        assert_eq!(
            diff_open_mode_for_stat(FileDiffStat {
                kind: FileChangeKind::Conflicted,
                ..base
            }),
            ChatDiffOpenMode::Conflict
        );
    }

    #[test]
    fn fingerprint_changes_when_file_list_changes() {
        let a = chat_edited_files_fingerprint(&[PathBuf::from("a.rs")]);
        let b = chat_edited_files_fingerprint(&[PathBuf::from("a.rs"), PathBuf::from("b.rs")]);
        assert_ne!(a, b);
    }
}
