use creso_core::{GitSettings, PostCommitCommand};
use creso_git::{FileChangeKind, RepoSummary, StatusEntry};

use super::{PrimaryGitAction, commit_action_availability, primary_action_model};

fn empty_summary() -> RepoSummary {
    RepoSummary {
        repo_root: std::path::PathBuf::new(),
        branch: String::from("main"),
        detached: false,
        upstream: None,
        ahead: 0,
        behind: 0,
        staged: Vec::new(),
        unstaged: Vec::new(),
        untracked: Vec::new(),
        conflicted: Vec::new(),
        in_merge: false,
        in_rebase: false,
        unborn: false,
    }
}

#[test]
fn permits_amend_and_undo_for_local_commits() {
    let summary = empty_summary();
    assert_eq!(commit_action_availability(&summary, false), (true, true));
    assert_eq!(commit_action_availability(&summary, true), (true, false));
    let ahead = RepoSummary {
        upstream: Some(String::from("origin/main")),
        ahead: 1,
        ..summary
    };
    assert_eq!(commit_action_availability(&ahead, false), (true, true));
}

#[test]
fn disables_amend_and_undo_during_special_states_or_without_commits() {
    for summary in [
        RepoSummary {
            detached: true,
            ..empty_summary()
        },
        RepoSummary {
            in_merge: true,
            ..empty_summary()
        },
        RepoSummary {
            in_rebase: true,
            ..empty_summary()
        },
        RepoSummary {
            unborn: true,
            ..empty_summary()
        },
    ] {
        assert_eq!(commit_action_availability(&summary, false), (false, false));
    }
}

#[test]
fn allows_undo_but_not_amend_for_a_pushed_commit() {
    let pushed = RepoSummary {
        upstream: Some(String::from("origin/main")),
        ..empty_summary()
    };
    assert!(pushed.head_is_pushed());
    assert_eq!(commit_action_availability(&pushed, false), (false, true));
    assert_eq!(commit_action_availability(&pushed, true), (false, false));
    let behind = RepoSummary {
        behind: 2,
        ..pushed
    };
    assert_eq!(commit_action_availability(&behind, false), (false, true));
}

#[test]
fn primary_action_switches_between_commit_publish_sync_and_continue() {
    let cfg = GitSettings::default();

    // Clean without upstream -> Publish Branch.
    let unpublished = empty_summary();
    let model = primary_action_model(&unpublished, &cfg, false);
    assert_eq!(model.action, PrimaryGitAction::PublishBranch);
    assert_eq!(model.label, "Publish Branch");

    // Dirty submodule alone must not block Publish Branch (Cursor / VS Code parity).
    let dirty_submodule = RepoSummary {
        unstaged: vec![StatusEntry {
            path: String::from("vendor/sub"),
            original_path: None,
            kind: FileChangeKind::Modified,
            is_submodule: true,
        }],
        ..empty_summary()
    };
    let model = primary_action_model(&dirty_submodule, &cfg, false);
    assert_eq!(model.action, PrimaryGitAction::PublishBranch);

    // Clean with upstream + ahead/behind -> Sync Changes.
    let diverged = RepoSummary {
        upstream: Some(String::from("origin/main")),
        behind: 1,
        ahead: 2,
        ..empty_summary()
    };
    let model = primary_action_model(&diverged, &cfg, false);
    assert_eq!(model.action, PrimaryGitAction::SyncChanges);
    assert_eq!(model.label, "Sync Changes 1↓ 2↑");

    // Local file changes present -> Commit takes priority over Sync/Publish.
    let dirty = RepoSummary {
        unstaged: vec![StatusEntry {
            path: String::from("src/lib.rs"),
            original_path: None,
            kind: FileChangeKind::Modified,
            is_submodule: false,
        }],
        ..diverged
    };
    let sync_cfg = GitSettings {
        post_commit_command: PostCommitCommand::Sync,
        ..cfg
    };
    let model = primary_action_model(&dirty, &sync_cfg, false);
    assert_eq!(
        model.action,
        PrimaryGitAction::Commit(PostCommitCommand::Sync)
    );
    assert_eq!(model.label, "Commit & Sync");

    // Rebase in progress -> Continue Rebase.
    let rebasing = RepoSummary {
        in_rebase: true,
        ..empty_summary()
    };
    let model = primary_action_model(&rebasing, &cfg, false);
    assert_eq!(model.action, PrimaryGitAction::ContinueRebase);
    assert!(!model.disabled);
}
