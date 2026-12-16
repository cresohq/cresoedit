//! "Fix and merge with agent": after a failed merge, an agent chat works in a worktree with a
//! copy of the PR branch (outside the user's checkout), resolves what blocks the merge, pushes,
//! and merges. The worktree is removed once the PR is no longer open.

use std::fs;
use std::path::{Path, PathBuf};

use creso_agents::ProviderId;
use creso_git::GitRepo;
use creso_github::{FixMerge, GhCli, PullRequestState, fix_merge_prompt};
use creso_pilot::PilotStore;
use gpui_kit::{App, Context, WeakEntity, Window};

use super::host::PullRequestChat;
use super::view::PullRequestsView;

const REMOTE: &str = "origin";

/// Local branch the fix worktree uses for PR `number`.
pub(crate) fn fix_branch(number: u64) -> String {
    format!("creso/pr-{number}")
}

/// PR number of a fix worktree folder (`pr-<number>`).
pub(crate) fn pr_number_of_dir(name: &str) -> Option<u64> {
    name.strip_prefix("pr-")?.parse().ok()
}

/// Creates (or recreates) the fix worktree for a PR from `origin/<head>`.
///
/// # Errors
///
/// Returns an error if the repository cannot be opened, the branch cannot be fetched,
/// or the fix worktree cannot be created.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
pub fn prepare_worktree(
    project: &Path,
    dir: &Path,
    number: u64,
    head: &str,
) -> Result<PathBuf, String> {
    let repo = GitRepo::discover(project).map_err(|err| err.to_string())?;
    repo.fetch_branch(REMOTE, head)
        .map_err(|err| format!("Could not fetch {head}: {err}"))?;
    let path = dir.join(format!("pr-{number}"));
    let _ = repo.remove_worktree(&path);
    if path.exists() {
        let _ = fs::remove_dir_all(&path);
    }
    fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    repo.add_worktree(&path, &fix_branch(number), &format!("{REMOTE}/{head}"))
        .map_err(|err| format!("Could not create the worktree: {err}"))?;
    Ok(path)
}

/// Removes fix worktrees of PRs that are no longer open.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
pub(crate) fn prune_fix_worktrees(project: &Path, open: &[u64]) {
    let dir = PilotStore::for_project(project).pr_worktrees_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    let Ok(repo) = GitRepo::discover(project) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(number) = pr_number_of_dir(&name) else {
            continue;
        };
        if open.contains(&number) {
            continue;
        }
        let path = entry.path();
        let _ = repo.remove_worktree(&path);
        if path.exists() {
            let _ = fs::remove_dir_all(&path);
        }
        let _ = repo.delete_branch(&fix_branch(number), true);
    }
}

impl PullRequestsView {
    /// Starts an agent chat that fixes the failed merge of the selected PR and merges it.
    pub(super) fn fix_merge_with_agent(
        &mut self,
        provider: ProviderId,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let (Some(gh), Some(pr), Some(notice)) = (
            self.gh(),
            self.model.selected_summary().cloned(),
            self.model.notice.clone(),
        ) else {
            return;
        };
        if !self
            .model
            .begin_action("Preparing a worktree for the agent…")
        {
            return;
        }
        let prompt = fix_merge_prompt(&FixMerge {
            number: pr.number,
            title: &pr.title,
            head: &pr.head,
            base: &pr.base,
            merge_flag: self.model.merge_method.flag(),
            delete_branch: self.model.delete_branch,
            error: &notice.text,
        });
        let project = self.project.clone();
        let dir = PilotStore::for_project(&project).pr_worktrees_dir();
        let (number, head) = (pr.number, pr.head);
        let task = cx
            .background_executor()
            .spawn(async move { prepare_worktree(&project, &dir, number, &head) });
        cx.spawn_in(window, async move |this, cx| {
            let prepared = task.await;
            let _ = this.update_in(cx, |view, window, cx| match prepared {
                Ok(path) => view.start_fix_chat(provider, path, prompt, gh, number, window, cx),
                Err(err) => {
                    view.model.finish_action(Err(err));
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one call site; the values belong together"
    )]
    fn start_fix_chat(
        &mut self,
        provider: ProviderId,
        path: PathBuf,
        prompt: String,
        gh: GhCli,
        number: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let created = self.host.start_chat(
            PullRequestChat {
                project: &self.project,
                worktree: Some(path),
                provider,
                prompt,
                title: format!("Fix and merge PR #{number}"),
            },
            cx,
        );
        let created = match created {
            Ok(created) => created,
            Err(err) => {
                self.model.finish_action(Err(err));
                cx.notify();
                return;
            }
        };
        let view = cx.weak_entity();
        let project = self.project.clone();
        self.host.watch_turn_end(
            created.chat_id,
            Box::new(move |_, cx| after_fix_turn(gh, project, number, view, cx)),
            cx,
        );
        self.model.finish_action(Ok(format!(
            "{} is fixing and merging #{number}. Follow it in the chat.",
            provider.display_name()
        )));
        self.host.show_chat(created.local_id, window, cx);
        cx.notify();
    }
}

/// After the agent's turn: refresh the view and drop the worktree once the PR is not open.
fn after_fix_turn(
    gh: GhCli,
    project: PathBuf,
    number: u64,
    view: WeakEntity<PullRequestsView>,
    cx: &App,
) {
    let task = cx.background_executor().spawn(async move {
        let state = gh.pr_state(number).ok();
        if state.is_some_and(|state| state != PullRequestState::Open) {
            prune_fix_worktrees(&project, &[]);
        }
        state
    });
    cx.spawn(async move |cx| {
        let state = task.await;
        let _ = view.update(cx, |view, cx| {
            if state == Some(PullRequestState::Merged) {
                view.model
                    .finish_action(Ok(format!("The agent merged #{number}.")));
            }
            view.refresh(cx);
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::{fix_branch, pr_number_of_dir, prepare_worktree};

    #[test]
    fn worktree_names_round_trip() {
        assert_eq!(fix_branch(7), "creso/pr-7");
        assert_eq!(pr_number_of_dir("pr-7"), Some(7));
        assert_eq!(pr_number_of_dir("issue-7"), None);
        assert_eq!(pr_number_of_dir("pr-x"), None);
    }
    #[test]
    fn failed_repository_lookup_does_not_create_fix_directory() -> Result<(), std::io::Error> {
        let temp = tempfile::tempdir()?;
        let missing_repository = temp.path().join("missing");
        let worktrees = temp.path().join("worktrees");

        assert!(prepare_worktree(&missing_repository, &worktrees, 7, "feature").is_err());
        assert!(!worktrees.exists());
        Ok(())
    }
}
