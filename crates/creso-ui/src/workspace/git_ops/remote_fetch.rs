//! Automatic background network fetches, which run outside the Git operation slot.

use std::time::Duration;

use creso_git::{GitErrorCode, GitRepo};
use gpui_kit::{Context, Window};
use tracing::{debug, warn};

use super::GitRemoteFetchScope;
use crate::workspace::CresoWorkspace;

pub(super) const GIT_BACKGROUND_FETCH_TIMEOUT: Duration = Duration::from_secs(15);
pub(super) const GIT_BACKGROUND_FULL_FETCH_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) fn log_automatic_fetch_failure(err: &creso_git::GitError) {
    if err.code() == GitErrorCode::CaseInsensitiveRefConflict {
        debug!(?err, "Automatic git fetch hit case-conflicting remote refs");
    } else {
        warn!(?err, "Automatic git fetch failed");
    }
}

/// Fetches the upstream of one submodule in the background, logging (not returning) failures.
fn fetch_submodule_remote(rel_path: &str, sub_repo: &GitRepo) {
    if let Err(err) = sub_repo.fetch_background(GIT_BACKGROUND_FETCH_TIMEOUT) {
        if err.code() == GitErrorCode::CaseInsensitiveRefConflict {
            debug!(
                submodule = %rel_path,
                ?err,
                "Automatic submodule git fetch hit case-conflicting remote refs"
            );
        } else {
            warn!(submodule = %rel_path, ?err, "Automatic submodule git fetch failed");
        }
    }
}

impl CresoWorkspace {
    /// Fetches remotes in the background without holding the operation slot, so stage and
    /// unstage never wait for a slow remote; a full refresh follows once the fetch ends.
    pub(crate) fn refresh_git_with_remote_async(
        &mut self,
        scope: GitRemoteFetchScope,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let Some(repo) = self.git.repo.clone() else {
            return;
        };
        if !self.git.queue.try_start_remote_fetch() {
            return;
        }
        let queue_gen = self.git.queue.generation();

        let root = repo.root().to_path_buf();
        let root_has_upstream = self
            .git
            .summary
            .as_ref()
            .is_some_and(|summary| summary.upstream.is_some());
        let submodules: Vec<(String, GitRepo)> = self
            .git
            .submodules
            .iter()
            .filter(|sub| sub.summary.upstream.is_some())
            .map(|sub| (sub.rel_path.clone(), sub.repo.clone()))
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            let fetch = cx
                .background_executor()
                .spawn(async move {
                    let fetch = match scope {
                        GitRemoteFetchScope::All => {
                            repo.fetch_all_background(GIT_BACKGROUND_FULL_FETCH_TIMEOUT)
                        }
                        GitRemoteFetchScope::Upstream if root_has_upstream => {
                            repo.fetch_background(GIT_BACKGROUND_FETCH_TIMEOUT)
                        }
                        GitRemoteFetchScope::Upstream => Ok(()),
                    };
                    for (rel_path, sub_repo) in &submodules {
                        fetch_submodule_remote(rel_path, sub_repo);
                    }
                    fetch
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if let Err(err) = &fetch
                    && ws.git.repo.as_ref().is_some_and(|repo| repo.root() == root)
                {
                    log_automatic_fetch_failure(err);
                }
                ws.finish_git_remote_fetch(queue_gen, window, cx);
            });
        })
        .detach();
    }
}
