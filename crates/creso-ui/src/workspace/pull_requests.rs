//! Workspace side of the PR view and Creso Pilot: patch diffs, PR checkout with open-editor
//! protection, and `gh` install / sign-in in the built-in terminal.
//!
//! Free functions over [`CresoWorkspace`] so the coordinator does not grow another `impl` file.

use std::path::PathBuf;

use creso_git::GitError;
use creso_github::{GhCli, gh_install_command, homebrew_available};
use creso_kit::component::diff::{DiffFile, DiffState};
use creso_kit::{AppContext as _, Context, Window};

use super::CresoWorkspace;
use crate::git_panel::{ActiveDiffView, live_diff_content_fingerprint};
use crate::tasks::run_command_in_terminal;

/// Where the GitHub CLI can be installed by hand.
const GH_INSTALL_URL: &str = "https://cli.github.com";

/// Shows a unified diff (e.g. one file of a PR) in the diff view, read-only.
pub(crate) fn open_patch_diff(
    ws: &mut CresoWorkspace,
    repo_root: PathBuf,
    title: String,
    rev: String,
    patch: &str,
    _window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    match DiffFile::parse(patch) {
        Ok(files) => show_parsed_diff(
            ws,
            repo_root,
            title,
            rev,
            files,
            live_diff_content_fingerprint(patch),
            cx,
        ),
        Err(err) => ws.set_error(tr!("git.pull_requests.could_not_parse_the_pr_diff", err)),
    }
    cx.notify();
}

pub(crate) fn show_parsed_diff(
    ws: &mut CresoWorkspace,
    repo_root: PathBuf,
    title: String,
    rev: String,
    files: Vec<DiffFile>,
    content_fingerprint: u64,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let diff_mode = ws.git.diff_mode;
    let state = cx.new(|cx| DiffState::new(files, cx).with_mode(diff_mode));
    // Leave the AI workspace so the diff is visible (like `present_active_diff`).
    ws.agent_fullscreen_open = false;
    ws.git.diff_request.invalidate();
    ws.git.active_diff = Some(ActiveDiffView {
        repo_root,
        rel_path: title,
        staged: false,
        untracked: false,
        commit_rev: Some(rev),
        content_fingerprint,
        refresh_failure: None,
        hunks: Vec::new(),
        encoding: creso_core::TextEncoding::Utf8,
        state: Some(state),
        image: None,
    });
}

/// Checks out a PR branch (`gh pr checkout`) through the queued branch checkout, which
/// blocks while affected editors have unsaved edits and reloads clean ones.
pub(crate) fn checkout_pull_request(
    ws: &mut CresoWorkspace,
    _project: PathBuf,
    number: u64,
    head: &str,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(repo_root) = ws.git.repo.as_ref().map(|repo| repo.root().to_path_buf()) else {
        ws.set_error(tr!("git.pull_requests.this_project_is_not_a_git"));
        cx.notify();
        return;
    };
    ws.run_git_file_operation(
        repo_root,
        tr!("git.pull_requests.checked_out_pr", number, head),
        move |repo| {
            GhCli::for_repo(repo.root())
                .and_then(|gh| gh.pr_checkout(number))
                .map_err(|err| {
                    GitError::command_failed(&["checkout"], String::new(), err.to_string())
                })
        },
        window,
        cx,
    );
}

/// Installs `gh` with Homebrew in the built-in terminal, or opens the download page.
pub(crate) fn install_gh_cli(window: &Window, cx: &Context<'_, CresoWorkspace>) {
    let task = cx
        .background_executor()
        .spawn(async move { homebrew_available() });
    cx.spawn_in(window, async move |this, cx| {
        let homebrew = task.await;
        let _ = this.update_in(cx, |ws, window, cx| match gh_install_command(homebrew) {
            Some(command) => {
                run_command_in_terminal(
                    ws,
                    tr!("git.pull_requests.install_gh"),
                    command,
                    window,
                    cx,
                );
            }
            None => cx.open_url(GH_INSTALL_URL),
        });
    })
    .detach();
}

/// Runs `gh auth login` in the built-in terminal.
pub(crate) fn run_gh_auth_login(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    run_command_in_terminal(
        ws,
        "gh auth login",
        "gh auth login --hostname github.com --git-protocol https --web",
        window,
        cx,
    );
}

/// Opens the fullscreen AI workspace on Creso Pilot (command palette).
pub(crate) fn open_pilot_view(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.with_chat(cx, |chat, cx| chat.open_pilot_view(window, cx));
}

/// Opens the fullscreen AI workspace on Routines (command palette, only while Routines is on).
pub(crate) fn open_routines_view(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.with_chat(cx, |chat, cx| chat.open_routines_view(window, cx));
}

/// Points the sidebar indicator and the Pilot stage at `project`'s runner after this window
/// switched projects, so neither keeps showing another project's Pilot.
pub(crate) fn follow_project_pilot(
    ws: &CresoWorkspace,
    project: &std::path::Path,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.sidebar_view
        .update(cx, |sidebar, cx| sidebar.follow_project_pilot(project, cx));
    let stage_on_screen = ws.agent_fullscreen_open;
    ws.agent_panel.update(cx, |panel, cx| {
        panel.follow_project_pilot(project, stage_on_screen, cx);
        panel.follow_project_routines(project, cx);
        panel.follow_project_github(project, stage_on_screen, cx);
    });
}
