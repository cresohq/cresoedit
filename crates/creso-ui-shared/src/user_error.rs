//! Maps domain errors to short, consistent status-bar messages.

use std::fmt::Display;

/// Subsystem that produced a user-visible failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorDomain {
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
    fn fallback(self) -> &'static str {
        match self {
            Self::Git => tr!("shared.user_error.git_operation_failed"),
            Self::Agent => tr!("shared.user_error.agent_operation_failed"),
            Self::Extension => tr!("shared.user_error.extension_operation_failed"),
            Self::Project => tr!("shared.user_error.project_operation_failed"),
            Self::Io => tr!("shared.user_error.file_operation_failed"),
            Self::Terminal => tr!("shared.user_error.terminal_operation_failed"),
        }
    }
}

/// Builds a stable status-bar string for `domain` + `detail`.
#[must_use]
pub fn user_message(domain: ErrorDomain, detail: impl Display) -> String {
    let detail = detail.to_string();
    let detail = detail.trim();
    if detail.is_empty() {
        return domain.fallback().to_owned();
    }
    match domain {
        ErrorDomain::Git => tr!("shared.user_error.git", detail),
        ErrorDomain::Agent => tr!("shared.user_error.agent", detail),
        ErrorDomain::Extension => tr!("shared.user_error.extension", detail),
        ErrorDomain::Project => tr!("shared.user_error.project", detail),
        ErrorDomain::Io => tr!("shared.user_error.file", detail),
        ErrorDomain::Terminal => tr!("shared.user_error.terminal", detail),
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
