//! Review a pinned result. Applying never re-resolves a moving source branch.
use super::{GitError, GitRepo};

#[derive(Debug)]
/// Result of an explicit fetch for a chat.
pub struct TargetReview {
    repo: GitRepo,
    reference: String,
    commit: String,
    patch: Vec<u8>,
}

impl GitRepo {
    /// Fetch only the requested branch without changing tags, `FETCH_HEAD` or the checkout.
    ///
    /// # Errors
    /// Returns an error on invalid inputs or any failed Git operation.
    pub fn review_target(
        self,
        chat: &str,
        base: &str,
        url: &str,
        branch: &str,
    ) -> Result<TargetReview, GitError> {
        if chat.is_empty()
            || !chat.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || !matches!(base.len(), 40 | 64)
            || !base.bytes().all(|b| b.is_ascii_hexdigit())
            || !(std::path::Path::new(url).is_absolute() || url.starts_with("ssh://"))
            || url.chars().any(char::is_control)
            || branch.contains([':', '*'])
        {
            return Err(GitError::InvalidBranchName("invalid target source".into()));
        }
        let source = format!("refs/heads/{branch}");
        self.run_git(&["check-ref-format", &source])?;
        let reference = format!("refs/creso/targets/{chat}");
        self.run_git_network(&[
            "fetch",
            "--no-tags",
            "--no-write-fetch-head",
            "--no-recurse-submodules",
            "--refmap=",
            "--",
            url,
            &format!("+{source}:{reference}"),
        ])?;
        let commit =
            String::from_utf8_lossy(&self.run_git(&["rev-parse", "--verify", &reference])?)
                .trim()
                .to_owned();
        let patch = self.run_git(&[
            "diff",
            "--binary",
            "--full-index",
            "--no-ext-diff",
            "--no-textconv",
            base,
            &commit,
            "--",
        ])?;
        Ok(TargetReview {
            repo: self,
            reference,
            commit,
            patch,
        })
    }
}
impl TargetReview {
    /// Patch against the original base.
    pub fn patch(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(&self.patch)
    }
    /// Reviewed commit.
    pub fn commit(&self) -> &str {
        &self.commit
    }
    /// Apply the reviewed patch. Git leaves conflicts in the index and working tree.
    ///
    /// # Errors
    /// Reports conflicts and dirty files that would be overwritten.
    pub fn apply(&self) -> Result<(), GitError> {
        self.repo
            .run_git_stdin(&["apply", "--3way", "--binary"], &self.patch)?;
        Ok(())
    }
    /// Keep the reviewed tip without switching branches.
    ///
    /// # Errors
    /// Fails for invalid or existing names.
    pub fn branch(&self, name: &str) -> Result<(), GitError> {
        self.repo.run_git(&["branch", "--", name, &self.commit])?;
        Ok(())
    }
    /// Remove only this review reference.
    ///
    /// # Errors
    /// Fails if another fetch replaced the tip.
    pub fn discard(&self) -> Result<(), GitError> {
        self.repo
            .run_git(&["update-ref", "-d", &self.reference, &self.commit])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::test_support::commit;
    use std::fs;

    #[test]
    fn isolated_review() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        assert!(
            std::process::Command::new("git")
                .current_dir(root)
                .args(["init", "-b", "main"])
                .status()?
                .success()
        );
        let repo = GitRepo::discover(root)?;
        repo.run_git(&["config", "core.autocrlf", "false"])?;
        repo.set_local_identity("Creso Test", "test@example.invalid")?;
        let file = root.join("a");
        fs::write(&file, "base\n")?;
        repo.stage_file("a")?;
        commit(&repo, "base")?;
        let base = repo.head_oid()?.ok_or("no HEAD")?;
        repo.run_git(&["switch", "-c", "result"])?;
        fs::write(&file, "target\n")?;
        repo.stage_file("a")?;
        commit(&repo, "target")?;
        repo.run_git(&["switch", "main"])?;
        let fetch = || {
            GitRepo::discover(root)?.review_target(
                "chat-1",
                &base,
                root.to_str().unwrap_or_default(),
                "result",
            )
        };
        let review = fetch()?;
        assert!(review.patch().contains("+target"));
        assert_eq!(fs::read_to_string(&file)?, "base\n");
        review.branch("kept")?;
        review.discard()?;
        assert!(
            repo.run_git(&["rev-parse", "--verify", "refs/creso/targets/chat-1"])
                .is_err()
        );
        repo.run_git(&["rev-parse", "--verify", "kept"])?;
        let review = fetch()?;
        review.apply()?;
        assert_eq!(fs::read_to_string(&file)?, "target\n");
        fs::write(&file, "local\n")?;
        repo.stage_file("a")?;
        commit(&repo, "local")?;
        assert!(review.apply().is_err());
        assert!(fs::read_to_string(file)?.contains("<<<<<<<"));
        Ok(())
    }
}
