//! When the first-run wizard closes and when it counts as done.
//!
//! The wizard ends only on purpose: finishing the last step, **Skip**, or Escape. Anything else
//! that closes "the open modal" (a click on the backdrop, a command that clears modals before
//! it runs, a window that is maximized or put into fullscreen) leaves it open on the same step.
//! The setting that hides it on later starts is written only when it ends on purpose, so a
//! wizard that disappears any other way (a crash, closing the window) shows again next time.

/// A request to close the open onboarding wizard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CloseRequest {
    /// **Finish** on the last step.
    Finish,
    /// The **Skip** button.
    Skip,
    /// Escape (the `DismissModal` action).
    Escape,
    /// A generic "close whatever modal is open": a click on the backdrop or a command that
    /// clears modals before it runs.
    Dismiss,
}

impl CloseRequest {
    /// Whether this request ends the wizard and marks the onboarding as done.
    pub(crate) const fn ends_onboarding(self) -> bool {
        match self {
            Self::Finish | Self::Skip | Self::Escape => true,
            Self::Dismiss => false,
        }
    }
}

/// Whether closing the wizard with `request` installs the `cresoedit` command: only **Finish**
/// with the checkbox on. **Skip** and Escape change nothing.
pub(crate) const fn installs_command(request: CloseRequest, install_command: bool) -> bool {
    install_command && matches!(request, CloseRequest::Finish)
}

/// Whether closing the wizard with `request` starts installing the checked official extensions:
/// only **Finish** when at least one extension is checked. **Skip** and Escape install nothing.
pub(crate) const fn installs_extensions(request: CloseRequest, has_selected: bool) -> bool {
    has_selected && matches!(request, CloseRequest::Finish)
}

/// Whether closing the wizard with `request` adds and imports the checked discovered projects:
/// only **Finish** when at least one project is selected. **Skip** and Escape add/import nothing.
pub(crate) const fn imports_projects(request: CloseRequest, has_selected: bool) -> bool {
    has_selected && matches!(request, CloseRequest::Finish)
}

/// Whether closing the wizard with `request` applies the CresoEdit MCP server choice: only
/// **Finish**. **Skip** and Escape leave the existing setting untouched.
pub(crate) const fn applies_cresoedit_mcp(request: CloseRequest) -> bool {
    matches!(request, CloseRequest::Finish)
}

/// Whether a start shows the wizard. `completed` is the saved setting, which only an ending
/// request ([`CloseRequest::ends_onboarding`]) sets.
pub(crate) const fn shows_on_start(completed: bool) -> bool {
    !completed
}

#[cfg(test)]
mod tests {
    use super::{
        CloseRequest, applies_cresoedit_mcp, imports_projects, installs_command,
        installs_extensions, shows_on_start,
    };

    #[test]
    fn only_finishing_with_the_checkbox_on_installs_the_command() {
        assert!(installs_command(CloseRequest::Finish, true));
        assert!(!installs_command(CloseRequest::Finish, false));
        assert!(!installs_command(CloseRequest::Skip, true));
        assert!(!installs_command(CloseRequest::Escape, true));
        assert!(!installs_command(CloseRequest::Dismiss, true));
    }

    #[test]
    fn only_finishing_installs_checked_extensions() {
        assert!(installs_extensions(CloseRequest::Finish, true));
        assert!(!installs_extensions(CloseRequest::Finish, false));
        assert!(!installs_extensions(CloseRequest::Skip, true));
        assert!(!installs_extensions(CloseRequest::Escape, true));
        assert!(!installs_extensions(CloseRequest::Dismiss, true));
    }

    #[test]
    fn only_finishing_imports_checked_projects() {
        assert!(imports_projects(CloseRequest::Finish, true));
        assert!(!imports_projects(CloseRequest::Finish, false));
        assert!(!imports_projects(CloseRequest::Skip, true));
        assert!(!imports_projects(CloseRequest::Escape, true));
        assert!(!imports_projects(CloseRequest::Dismiss, true));
    }

    #[test]
    fn only_finishing_applies_the_cresoedit_mcp_choice() {
        assert!(applies_cresoedit_mcp(CloseRequest::Finish));
        assert!(!applies_cresoedit_mcp(CloseRequest::Skip));
        assert!(!applies_cresoedit_mcp(CloseRequest::Escape));
        assert!(!applies_cresoedit_mcp(CloseRequest::Dismiss));
    }

    #[test]
    fn only_finish_skip_and_escape_end_the_wizard() {
        assert!(CloseRequest::Finish.ends_onboarding());
        assert!(CloseRequest::Skip.ends_onboarding());
        assert!(CloseRequest::Escape.ends_onboarding());
        // A backdrop click or a command that clears modals leaves it open.
        assert!(!CloseRequest::Dismiss.ends_onboarding());
    }

    #[test]
    fn a_wizard_that_was_never_ended_shows_again_on_the_next_start() {
        // A crash or a closed window leaves the saved setting unset.
        assert!(shows_on_start(false));
        assert!(!shows_on_start(true));
    }
}
