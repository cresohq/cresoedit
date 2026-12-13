//! Reading the project's remotes and the star count.

use std::path::PathBuf;
use std::time::Duration;

use crate::remote::GithubRepo;
use crate::run::{self, Cancel, RunError};

/// Time allowed for one `gh api` call.
const GH_TIMEOUT: Duration = Duration::from_secs(20);
/// Time allowed for reading the remotes, locally or over SSH.
const GIT_TIMEOUT: Duration = Duration::from_secs(15);

/// Why the star count could not be read. Every kind is shown quietly in the tooltip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StarsFailure {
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
    pub(crate) const fn describe(self) -> &'static str {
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
    pub(crate) const fn is_transient(self) -> bool {
        matches!(self, Self::Offline | Self::Other)
    }

    /// Maps a failed `gh` run. `None` for a cancelled command, which is not a failure.
    pub(crate) fn classify(error: &RunError) -> Option<Self> {
        Some(match error {
            RunError::Cancelled => return None,
            RunError::Missing => Self::MissingGh,
            RunError::Timeout => Self::Offline,
            RunError::Failed(message) => classify_message(message),
        })
    }
}

fn classify_message(message: &str) -> StarsFailure {
    let lower = message.to_ascii_lowercase();
    if lower.contains("gh auth login") || lower.contains("not logged into any github hosts") {
        StarsFailure::SignedOut
    } else if lower.contains("rate limit") || lower.contains("http 429") {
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
pub(crate) fn parse_star_count(output: &str) -> Option<u64> {
    output.trim().parse().ok()
}

/// The programs this extension runs, found once at start.
#[derive(Debug, Clone, Default)]
pub(crate) struct Tools {
    pub(crate) gh: Option<PathBuf>,
    pub(crate) git: Option<PathBuf>,
    pub(crate) ssh: Option<PathBuf>,
}

impl Tools {
    /// Looks the programs up in `PATH`.
    pub(crate) fn from_path() -> Self {
        Self {
            gh: run::find_program("gh"),
            git: run::find_program("git"),
            ssh: run::find_program("ssh"),
        }
    }
}

/// The current number of stars of `repo` (one `gh api` call). Blocking.
///
/// Returns `None` when cancelled.
pub(crate) fn star_count(
    tools: &Tools,
    repo: &GithubRepo,
    cancel: &Cancel,
) -> Option<Result<u64, StarsFailure>> {
    let Some(gh) = &tools.gh else {
        return Some(Err(StarsFailure::MissingGh));
    };
    let endpoint = format!("repos/{}/{}", repo.owner, repo.name);
    match run::run(
        gh,
        // The remotes name github.com repositories, also when `GH_HOST` points elsewhere.
        &[
            "api",
            "--hostname",
            "github.com",
            &endpoint,
            "--jq",
            ".stargazers_count",
        ],
        GH_TIMEOUT,
        cancel,
    ) {
        Ok(output) => Some(parse_star_count(&output).ok_or(StarsFailure::Other)),
        Err(error) => StarsFailure::classify(&error).map(Err),
    }
}

/// Where the project lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Location {
    /// A local folder.
    Local(String),
    /// A folder on an SSH host.
    Remote { host: String, path: String },
}

impl Location {
    /// Reads the project root the host sent (`ssh://host/path` for remote projects).
    pub(crate) fn parse(root: &str, remote: bool) -> Option<Self> {
        if !remote {
            return Some(Self::Local(root.to_owned()));
        }
        let rest = root.strip_prefix("ssh:")?.trim_start_matches('/');
        let (host, path) = rest.split_at(rest.find('/')?);
        // Like CresoEdit's own check. A host starting with `-` would be read as an ssh option.
        let valid_host = !host.is_empty()
            && !host.starts_with('-')
            && !host.chars().any(|c| c.is_whitespace() || c.is_control());
        valid_host.then(|| Self::Remote {
            host: host.to_owned(),
            path: path.to_owned(),
        })
    }
}

/// Wraps `text` in single quotes for a POSIX shell.
fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// What reading the project's remotes gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Remotes {
    /// `git config --get-regexp` output; empty without remotes.
    Read(String),
    /// No Git repository, or Git or SSH is missing: retrying does not help.
    Missing,
    /// The host or Git did not answer in time; worth another try later.
    Unreachable,
}

impl Remotes {
    fn from_run(result: Result<String, RunError>, remote: bool) -> Self {
        match result {
            Ok(output) => Self::Read(output),
            // `git config --get-regexp` exits with 1 and no output when nothing matches.
            Err(RunError::Failed(message)) if message.is_empty() => Self::Read(String::new()),
            Err(RunError::Failed(message))
                if remote
                    && !message
                        .to_ascii_lowercase()
                        .contains("not a git repository") =>
            {
                Self::Unreachable
            }
            Err(RunError::Timeout | RunError::Cancelled) => Self::Unreachable,
            Err(RunError::Failed(_) | RunError::Missing) => Self::Missing,
        }
    }
}

/// Reads the project's remotes with `git config --get-regexp`. Blocking.
pub(crate) fn remote_settings(tools: &Tools, location: &Location, cancel: &Cancel) -> Remotes {
    const PATTERN: &str = "^remote\\.";
    let result = match location {
        Location::Local(root) => {
            let Some(git) = tools.git.as_ref() else {
                return Remotes::Missing;
            };
            run::run(
                git,
                &["-C", root, "config", "--get-regexp", PATTERN],
                GIT_TIMEOUT,
                cancel,
            )
        }
        Location::Remote { host, path } => {
            // Batch mode never prompts: a host that needs a password simply shows no badge.
            let Some(ssh) = tools.ssh.as_ref() else {
                return Remotes::Missing;
            };
            let command = format!(
                "git -C {} config --get-regexp {}",
                shell_quote(path),
                shell_quote(PATTERN)
            );
            run::run(
                ssh,
                &[
                    "-o",
                    "BatchMode=yes",
                    "-o",
                    "ConnectTimeout=10",
                    "--",
                    host,
                    &command,
                ],
                GIT_TIMEOUT,
                cancel,
            )
        }
    };
    Remotes::from_run(result, matches!(location, Location::Remote { .. }))
}

#[cfg(test)]
mod tests {
    use super::{Location, RunError, StarsFailure, parse_star_count, shell_quote};

    #[test]
    fn parses_counts_including_zero() {
        assert_eq!(parse_star_count("0\n"), Some(0));
        assert_eq!(parse_star_count("12345"), Some(12345));
        assert_eq!(parse_star_count(""), None);
        assert_eq!(parse_star_count("null"), None);
        assert_eq!(parse_star_count("-1"), None);
    }

    #[test]
    fn classifies_gh_failures() {
        let failed = |message: &str| RunError::Failed(message.to_owned());
        let cases = [
            (RunError::Missing, Some(StarsFailure::MissingGh)),
            (RunError::Timeout, Some(StarsFailure::Offline)),
            (RunError::Cancelled, None),
            (
                failed("To get started with GitHub CLI, please run:  gh auth login"),
                Some(StarsFailure::SignedOut),
            ),
            (
                failed("API rate limit exceeded for user ID 1. (HTTP 403)"),
                Some(StarsFailure::RateLimited),
            ),
            (
                failed("Bad credentials (HTTP 401)"),
                Some(StarsFailure::SignedOut),
            ),
            (failed("Not Found (HTTP 404)"), Some(StarsFailure::NotFound)),
            (
                failed("error connecting to api.github.com"),
                Some(StarsFailure::Offline),
            ),
            (failed("something else"), Some(StarsFailure::Other)),
        ];
        for (error, expected) in cases {
            assert_eq!(StarsFailure::classify(&error), expected, "{error:?}");
        }
    }

    #[test]
    fn reads_local_and_remote_roots() {
        assert_eq!(
            Location::parse("/home/ada/app", false),
            Some(Location::Local("/home/ada/app".into()))
        );
        assert_eq!(
            Location::parse("ssh://dev-box/srv/app", true),
            Some(Location::Remote {
                host: "dev-box".into(),
                path: "/srv/app".into()
            })
        );
        assert_eq!(Location::parse("ssh://-oProxy=x/srv", true), None);
        assert_eq!(Location::parse("ssh://host", true), None);
        assert_eq!(Location::parse("/local", true), None);
    }

    #[test]
    fn tells_missing_remotes_from_unreachable_hosts() {
        use super::Remotes;
        let failed = |message: &str| Err(RunError::Failed(message.into()));
        assert_eq!(
            Remotes::from_run(Ok("x".into()), false),
            Remotes::Read("x".into())
        );
        assert_eq!(
            Remotes::from_run(failed(""), true),
            Remotes::Read(String::new())
        );
        assert_eq!(
            Remotes::from_run(failed("fatal: not a git repository"), false),
            Remotes::Missing
        );
        assert_eq!(
            Remotes::from_run(failed("fatal: not a git repository"), true),
            Remotes::Missing
        );
        assert_eq!(
            Remotes::from_run(failed("Connection timed out"), true),
            Remotes::Unreachable
        );
        assert_eq!(
            Remotes::from_run(Err(RunError::Timeout), false),
            Remotes::Unreachable
        );
        assert_eq!(
            Remotes::from_run(Err(RunError::Missing), true),
            Remotes::Missing
        );
    }

    #[test]
    fn quotes_paths_for_the_remote_shell() {
        assert_eq!(shell_quote("/srv/my app"), "'/srv/my app'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }
}
