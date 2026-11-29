//! Maps domain errors to short, consistent status-bar messages.

use std::fmt::Display;

/// Subsystem that produced a user-visible failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ErrorDomain {
    /// Git status, diff, commit, push/pull, profiles.
    Git,
    /// Agent hub, CLI, chat, profiles.
    Agent,
    /// Native extensions / add-ons.
    Extension,
    /// Project open, scan, watcher, tree.
    Project,
    /// File open/save and other disk I/O.
    Io,
    /// Integrated terminal / PTY.
    Terminal,
}

impl ErrorDomain {
    const fn fallback(self) -> &'static str {
        match self {
            Self::Git => "Git operation failed.",
            Self::Agent => "Agent operation failed.",
            Self::Extension => "Extension operation failed.",
            Self::Project => "Project operation failed.",
            Self::Io => "File operation failed.",
            Self::Terminal => "Terminal operation failed.",
        }
    }
}

/// Builds a stable status-bar string for `domain` + `detail`.
#[must_use]
pub(crate) fn user_message(domain: ErrorDomain, detail: impl Display) -> String {
    let detail = detail.to_string();
    let detail = detail.trim();
    if detail.is_empty() {
        return domain.fallback().to_owned();
    }
    match domain {
        ErrorDomain::Git => format!("Git: {detail}"),
        ErrorDomain::Agent => format!("Agent: {detail}"),
        ErrorDomain::Extension => format!("Extension: {detail}"),
        ErrorDomain::Project => format!("Project: {detail}"),
        ErrorDomain::Io => format!("File: {detail}"),
        ErrorDomain::Terminal => format!("Terminal: {detail}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{ErrorDomain, user_message};

    #[test]
    fn prefixes_domain_and_trims_detail() {
        assert_eq!(
            user_message(ErrorDomain::Git, "  push rejected  "),
            "Git: push rejected"
        );
        assert_eq!(
            user_message(ErrorDomain::Agent, "CLI missing"),
            "Agent: CLI missing"
        );
        assert_eq!(
            user_message(ErrorDomain::Extension, "permission denied"),
            "Extension: permission denied"
        );
    }

    #[test]
    fn empty_detail_uses_fallback() {
        assert_eq!(
            user_message(ErrorDomain::Io, "   "),
            "File operation failed."
        );
        assert_eq!(
            user_message(ErrorDomain::Project, ""),
            "Project operation failed."
        );
    }
}
