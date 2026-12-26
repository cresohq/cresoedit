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
    pub fn title(self) -> &'static str {
        match self {
            Self::Providers => tr!("pilot.settings_pages.providers"),
            Self::Issues => tr!("pilot.settings_pages.issues"),
            Self::Environment => tr!("pilot.settings_pages.environment"),
            Self::Workflow => tr!("pilot.settings_pages.workflow"),
            Self::Safety => tr!("pilot.settings_pages.safety"),
        }
    }

    /// The page's row in the Settings search results.
    pub fn search_label(self) -> &'static str {
        match self {
            Self::Providers => tr!("pilot.settings_pages.pilot_providers"),
            Self::Issues => tr!("pilot.settings_pages.pilot_issue_processing"),
            Self::Environment => tr!("pilot.settings_pages.pilot_run_environment"),
            Self::Workflow => tr!("pilot.settings_pages.pilot_workflow_prompt"),
            Self::Safety => tr!("pilot.settings_pages.pilot_notifications_and_safety"),
        }
    }

    /// What the page has, for the search results.
    pub fn summary(self) -> &'static str {
        match self {
            Self::Providers => tr!("pilot.settings_pages.agents_accounts_models_thinking_levels"),
            Self::Issues => {
                tr!("pilot.settings_pages.pickup_label_base_branch_finishing_an")
            }
            Self::Environment => tr!("pilot.settings_pages.template_and_environment_variables_of"),
            Self::Workflow => tr!("pilot.settings_pages.the_prompt_every_run_starts_with"),
            Self::Safety => tr!("pilot.settings_pages.desktop_notifications_and_the_full"),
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
