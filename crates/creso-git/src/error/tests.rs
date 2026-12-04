
use super::{GitError, GitErrorCode, classify_git_error};

#[test]
fn classifies_common_git_errors() {
    assert_eq!(
        classify_git_error(
            "pull",
            "Auto-merging a.txt\nCONFLICT (content): Merge conflict in a.txt\nAutomatic merge failed; fix conflicts and then commit the result.",
            ""
        ),
        GitErrorCode::Conflict
    );
    assert_eq!(
        classify_git_error("stash", "CONFLICT (content): Merge conflict in a.txt", ""),
        GitErrorCode::StashConflict
    );
    assert_eq!(
        classify_git_error(
            "push",
            "",
            "To github.com:org/repo.git\n ! [rejected] main -> main (non-fast-forward)\nerror: failed to push some refs"
        ),
        GitErrorCode::PushRejected
    );
    assert_eq!(
        classify_git_error("push", "", " ! [rejected] main -> main (stale info)"),
        GitErrorCode::ForcePushWithLeaseRejected
    );
    assert_eq!(
        classify_git_error(
            "pull",
            "",
            "error: Your local changes to the following files would be overwritten by merge:\n\tsrc/main.rs\nPlease commit your changes or stash them before you merge."
        ),
        GitErrorCode::DirtyWorkTree
    );
    assert_eq!(
        classify_git_error(
            "commit",
            "",
            "fatal: Unable to create '/repo/.git/index.lock': File exists."
        ),
        GitErrorCode::RepositoryIsLocked
    );
    assert_eq!(
        classify_git_error(
            "fetch",
            "",
            "error: cannot lock ref 'refs/remotes/origin/main': is at abc"
        ),
        GitErrorCode::CantLockRef
    );
    assert_eq!(
        classify_git_error(
            "push",
            "",
            "fatal: Authentication failed for 'https://github.com/org/repo.git/'"
        ),
        GitErrorCode::AuthenticationFailed
    );
    assert_eq!(
        classify_git_error(
            "commit",
            "",
            "Author identity unknown\n*** Please tell me who you are."
        ),
        GitErrorCode::NoUserNameConfigured
    );
    assert_eq!(
        classify_git_error(
            "pull",
            "",
            " ! [rejected] v1.0 -> v1.0 (would clobber existing tag)"
        ),
        GitErrorCode::TagConflict
    );
    assert_eq!(
        classify_git_error(
            "push",
            "",
            "fatal: The current branch feat has no upstream branch."
        ),
        GitErrorCode::NoUpstreamBranch
    );
    assert_eq!(
        classify_git_error(
            "fetch",
            "",
            "error: You're on a case-insensitive filesystem, and the remote you are\n\
                 trying to fetch from has references that only differ in casing.\n\
                 error: cannot lock ref 'refs/remotes/origin/hotfix/x': Unable to create \
                 '/repo/.git/refs/remotes/origin/hotfix/x.lock': File exists.\n\n\
                 Another git process seems to be running in this repository, or the lock file may be stale"
        ),
        GitErrorCode::CaseInsensitiveRefConflict
    );
}

#[test]
fn formats_command_output_for_diagnostics() {
    let err = GitError::command_failed(
        &["pull", "--tags", "origin", "main"],
        "CONFLICT (content): Merge conflict in foo.rs",
        "Automatic merge failed",
    );
    assert_eq!(err.code(), GitErrorCode::Conflict);
    let formatted = err.format_command_output().unwrap_or_default();
    assert!(formatted.contains("> git pull --tags origin main"));
    assert!(formatted.contains("CONFLICT (content)"));
    assert!(formatted.contains("Automatic merge failed"));
}

#[test]
fn identifies_retryable_lock_codes() {
    assert!(GitErrorCode::RepositoryIsLocked.is_retryable_lock());
    assert!(GitErrorCode::CantLockRef.is_retryable_lock());
    assert!(GitErrorCode::CantRebaseMultipleBranches.is_retryable_lock());
    assert!(!GitErrorCode::Conflict.is_retryable_lock());
    assert!(!GitErrorCode::PushRejected.is_retryable_lock());
    assert!(!GitErrorCode::CaseInsensitiveRefConflict.is_retryable_lock());
}
