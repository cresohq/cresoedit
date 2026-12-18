//! Status-only refresh after stage / unstage: one `git status` per touched repository instead of
//! the full branch, history, stash and submodule reload.

use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;

use gpui_kit::{Context, Window};

use crate::git_panel::GitChangeKey;
use crate::workspace::CresoWorkspace;
use crate::workspace::git_queue::GitRefreshScope;
use crate::workspace::git_selection::ordered_git_keys;

impl CresoWorkspace {
    /// Reloads only the status of `roots` (root repository or submodules). Holds the queue slot.
    pub(super) fn spawn_git_status_only_refresh(
        &self,
        roots: BTreeSet<PathBuf>,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let queue_gen = self.git.queue.generation();
        let epoch = self.git.queue.snapshot_epoch();
        let repos: Vec<_> = roots
            .iter()
            .cloned()
            .filter_map(|root| self.git_repo_for_root(&root).map(|repo| (root, repo)))
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            let results = cx
                .background_executor()
                .spawn(async move {
                    repos
                        .into_iter()
                        .filter_map(|(root, repo)| {
                            repo.status().ok().map(|summary| (root, summary))
                        })
                        .collect::<Vec<_>>()
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                // Dropped when another stage / unstage started meanwhile, so its optimistic rows
                // do not jump back; re-requested so it runs after the queued actions.
                if ws.git.queue.is_snapshot_current(epoch) {
                    let mut changed = false;
                    for (root, summary) in results {
                        if ws.git_summary_for_root(&root) == Some(&summary) {
                            continue;
                        }
                        changed = true;
                        let valid: HashSet<GitChangeKey> =
                            ordered_git_keys(&summary).into_iter().collect();
                        if let Some(selected) = ws.git_selected_mut_for_root(&root) {
                            selected.retain(|key| valid.contains(key));
                        }
                        ws.set_git_summary_for_root(&root, summary);
                    }
                    if changed {
                        ws.bump_chat_changed_files_stats(window, cx);
                        cx.notify();
                    }
                } else {
                    ws.request_git_refresh(GitRefreshScope::Status(roots), window, cx);
                }
                ws.finish_git_queue_step(queue_gen, window, cx);
            });
        })
        .detach();
    }
}
