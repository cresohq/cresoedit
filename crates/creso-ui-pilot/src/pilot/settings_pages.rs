//! The pages of Settings → Creso Pilot, and the names Settings search finds them by.

/// A page of the Pilot settings; they share one draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PilotSettingsPage {
    Providers,
    Issues,
    Environment,
    Workflow,
    Safety,
}

impl PilotSettingsPage {
    pub const ALL: [Self; 5] = [
        Self::Providers,
        Self::Issues,
        Self::Environment,
        Self::Workflow,
        Self::Safety,
    ];

    /// Text of the page's tab.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Providers => "Providers",
            Self::Issues => "Issues",
            Self::Environment => "Environment",
            Self::Workflow => "Workflow",
            Self::Safety => "Safety",
        }
    }

    /// The page's row in the Settings search results.
    pub const fn search_label(self) -> &'static str {
        match self {
            Self::Providers => "Pilot providers",
            Self::Issues => "Pilot issue processing",
            Self::Environment => "Pilot run environment",
            Self::Workflow => "Pilot workflow prompt",
            Self::Safety => "Pilot notifications and safety",
        }
    }

    /// What the page has, for the search results.
    pub const fn summary(self) -> &'static str {
        match self {
            Self::Providers => "Agents, accounts, models, thinking levels, and their priority",
            Self::Issues => {
                "Pickup label, base branch, finishing an issue, parallel issues, checks, and retry interval"
            }
            Self::Environment => "Template and environment variables of the runs",
            Self::Workflow => "The prompt every run starts with",
            Self::Safety => "Desktop notifications and the full-auto confirmation",
        }
    }

    /// Setting names (and common words for them) the page is found by.
    pub const fn keywords(self) -> &'static [&'static str] {
        match self {
            Self::Providers => &["agent", "account", "model", "thinking level", "priority"],
            Self::Issues => &[
                "pickup label",
                "agent:ready",
                "base branch",
                "when an issue is done",
                "open a pull request",
                "merge into the base branch",
                "delete remote branch after merge",
                "parallel issues",
                "checks one at a time",
                "retry interval",
                "queue",
            ],
            Self::Environment => &["template", "environment variables", "env"],
            Self::Workflow => &["workflow.md", "prompt"],
            Self::Safety => &[
                "desktop notifications",
                "full-auto confirmation",
                "full auto",
                "revoke",
            ],
        }
    }
}
