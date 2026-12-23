//! GitHub integration through the `gh` CLI for CresoEdit.
//!
//! Everything goes through `gh` (no own API client): detection and sign-in status, pull request
//! listing, details, diffs and actions, GitHub Actions workflow runs, and the issue queries Creso Pilot needs. Parsing of `gh`
//! JSON output and state mapping are pure functions with unit tests. No UI dependencies: callers
//! run every command on a background thread.

pub mod actions;
pub mod cli;
pub mod error;
pub mod issues;
pub mod label_events;
pub mod labels;
pub mod patch;
pub mod pr;
pub mod review;

pub use actions::{
    DispatchRequest, InputKind, JobStep, RunConclusion, RunDetail, RunJob, RunLog, RunOperation,
    RunStatus, Workflow, WorkflowInput, WorkflowRun,
};
pub use cli::{
    CancelToken, GhCli, GhStatus, TailOutput, detect_gh, gh_install_command, homebrew_available,
};
pub use error::GhError;
pub use issues::{IssueState, IssueSummary, RepoInfo};
pub use labels::{LabelPage, RepoLabel};
pub use patch::{FilePatch, split_patch_by_file};
pub use pr::{
    CheckState, CheckSummary, MergeMethod, PrComment, PrFile, PullRequestDetail, PullRequestState,
    PullRequestSummary, ReviewAction, ReviewState, ReviewSummary,
};
pub use review::{
    AGENT_REVIEW_MARKER, FixMerge, agent_review_body, fix_merge_prompt, review_prompt,
};
