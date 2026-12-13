//! Reading a repository's star count through `gh api`.

use crate::{GhCli, GhError};

use super::GithubRepo;

/// Why the star count could not be read. Every kind is shown quietly in the badge's tooltip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StarsFailure {
    /// The GitHub CLI is not installed.
    MissingGh,
    /// `gh` is not signed in, or its token was rejected.
    SignedOut,
    /// GitHub's API rate limit is used up.
    RateLimited,
    /// The repository does not exist or the account cannot see it.
    NotFound,
    /// No network connection, or GitHub did not answer in time.
    Offline,
    /// Any other error.
    Other,
}

impl StarsFailure {
    /// Short explanation for the tooltip.
    pub const fn describe(self) -> &'static str {
        match self {
            Self::MissingGh => "GitHub CLI (gh) is not installed.",
            Self::SignedOut => "GitHub CLI is not signed in. Run `gh auth login`.",
            Self::RateLimited => "GitHub's API rate limit is reached.",
            Self::NotFound => "The repository was not found on GitHub.",
            Self::Offline => "GitHub could not be reached.",
            Self::Other => "The star count could not be loaded.",
        }
    }

    /// Whether the failure usually goes away on its own soon (worth an earlier retry).
    pub const fn is_transient(self) -> bool {
        matches!(self, Self::Offline | Self::Other)
    }

    /// Maps a `gh` error. `None` for a cancelled command, which is not a failure.
    pub fn classify(error: &GhError) -> Option<Self> {
        Some(match error {
            GhError::Cancelled(_) => return None,
            GhError::NotInstalled => Self::MissingGh,
            GhError::NotSignedIn => Self::SignedOut,
            GhError::Timeout(_) => Self::Offline,
            GhError::Command { message, .. } => classify_message(message),
            GhError::Io(_) | GhError::Json(_) | GhError::Invalid(_) => Self::Other,
        })
    }
}

fn classify_message(message: &str) -> StarsFailure {
    let lower = message.to_ascii_lowercase();
    if lower.contains("rate limit") || lower.contains("http 429") {
        StarsFailure::RateLimited
    } else if lower.contains("http 401") || lower.contains("bad credentials") {
        StarsFailure::SignedOut
    } else if lower.contains("http 404") || lower.contains("not found") {
        StarsFailure::NotFound
    } else if [
        "error connecting to",
        "dial tcp",
        "no such host",
        "could not resolve",
        "connection refused",
        "network is unreachable",
        "i/o timeout",
        "tls handshake timeout",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        StarsFailure::Offline
    } else {
        StarsFailure::Other
    }
}

/// Parses the output of `gh api repos/<owner>/<name> --jq .stargazers_count`.
///
/// # Errors
///
/// Returns [`GhError::Invalid`] unless the output is a non-negative integer.
pub fn parse_star_count(output: &str) -> Result<u64, GhError> {
    output
        .trim()
        .parse()
        .map_err(|_| GhError::Invalid(format!("unexpected star count: {}", output.trim())))
}

impl GhCli {
    /// The current number of stars of `repo` (one `gh api` call). Blocking: run off the UI thread.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails, is cancelled, or prints something else than a count.
    pub fn star_count(&self, repo: &GithubRepo) -> Result<u64, GhError> {
        let endpoint = format!("repos/{}/{}", repo.owner, repo.name);
        let out = self.run(&["api", &endpoint, "--jq", ".stargazers_count"])?;
        parse_star_count(&out)
    }
}
