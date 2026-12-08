//! Pure Rust Git engine for CresoEdit: status, diffs, branches, commits, remotes, and gutter marks.
//!
//! Zero UI dependencies: all Git operations run off the UI thread and are integration-tested
//! against real temporary Git repositories.

pub mod blame;
pub mod client;
pub mod error;
pub mod hunks;
pub mod parser;
pub mod types;

pub use blame::{BlameCommit, FileBlame, LineBlame, parse_blame_porcelain};
pub use client::{GitCancelToken, GitRepo, NETWORK_STALL_TIMEOUT, NETWORK_TOTAL_TIMEOUT};
pub use error::{GitError, GitErrorCode, classify_git_error};
pub use hunks::{
    DiffHunk, HunkApplyMode, build_single_hunk_patch, find_hunk_for_line, parse_unified_hunks,
};
pub use parser::{
    build_untracked_unified_patch, compute_gutter_marks, parse_log_graph, parse_porcelain_v2_z,
};
pub use types::{
    BranchInfo, CommitNode, CommitOptions, FetchOptions, FileChangeKind, FileDiffStat,
    ForcePushMode, GitIdentity, GutterChangeKind, GutterMark, ImageDiffBytes, PullMode,
    PullOptions, PushOptions, RepoSummary, StashEntry, StashOptions, StatusEntry, SubmoduleInfo,
    SyncOptions,
};
