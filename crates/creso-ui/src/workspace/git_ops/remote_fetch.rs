//! Automatic background network fetches, which run outside the Git operation slot.

use std::time::Duration;

use creso_git::{GitErrorCode, GitRepo};
use tracing::{debug, warn};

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
pub(super) fn fetch_submodule_remote(rel_path: &str, sub_repo: &GitRepo) {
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
