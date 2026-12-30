//! What the options of the command line start.

use std::io;
use std::path::Path;

use creso_agents::AgentProfilesConfig;
use creso_chats_client::protocol::ChatSettings as ToldSettings;
use creso_core::AppConfig;
use creso_ssh::path::plain;

use crate::args::ChatOptions;
use crate::chat_settings::{ChatMode, ChatSettings, SettingChange};
use crate::client::{Client, Goal, Wishes};
use crate::place::Place;
use crate::providers::{choose_provider, instead_of_default, resolve_start};

/// A chat that is about to be shown.
pub(crate) struct Opening {
    pub(crate) place: Place,
    profiles: AgentProfilesConfig,
    told: ToldSettings,
    goal: Goal,
    settings: ChatSettings,
    wishes: Wishes,
    changes: Vec<SettingChange>,
    /// Subagents were asked for, but there is no agent to delegate to.
    pub(crate) lacks_targets: bool,
    /// Another agent starts than the default one.
    pub(crate) notice: Option<String>,
}

/// Finds out what `opts` ask for in `cwd`. Nothing is started yet.
pub(crate) fn open(
    opts: &ChatOptions,
    profiles: AgentProfilesConfig,
    cwd: &Path,
) -> Result<Opening, String> {
    let (model, effort) = (opts.model.clone(), opts.effort.clone());
    let mut changes = Vec::new();
    let (goal, settings, profile_id) = if opts.go_on {
        // Without `--mode`, the chat keeps the one it has.
        let approval = opts.mode.map(ChatMode::approval);
        changes.extend(approval.map(SettingChange::Approval));
        let provider = choose_provider(opts, &profiles);
        let settings = ChatSettings::new(provider, opts.mode, model, effort);
        (Goal::Latest, settings, None)
    } else {
        // A new one asks, whatever the settings of the app say.
        let (provider, profile) = resolve_start(opts, &profiles)?;
        let mode = opts.mode.or(Some(ChatMode::Ask));
        let settings = ChatSettings::new(provider, mode, model, effort);
        (Goal::New, settings, profile.map(|profile| profile.id))
    };
    let default = profiles.default_provider;
    let provider = settings.provider();
    let is_other = goal == Goal::New && opts.provider.is_none() && provider != default;
    let config = AppConfig::load_default_or_default().config;
    Ok(Opening {
        place: Place::of(cwd),
        profiles,
        goal,
        settings,
        wishes: Wishes {
            profile_id,
            delegate: opts.delegate,
            unasked: opts.skip_permissions,
        },
        changes,
        lacks_targets: opts.delegate && !config.agent_delegation.is_active(),
        notice: is_other.then(|| instead_of_default(provider, default)),
        told: ToldSettings::of(&config),
    })
}

impl Opening {
    /// Connects to the chat manager by `connect` and opens the chat there.
    pub(crate) fn start(self, connect: impl FnMut(u64) -> io::Result<()> + 'static) -> Client {
        let mut client = Client::new(
            self.place,
            self.profiles,
            self.told,
            (self.goal, self.settings),
            self.wishes,
            Box::new(connect),
        );
        client.connect();
        client.change(self.changes);
        client
    }

    /// For output that cannot show a suggested next message: the agent then makes none, because
    /// they use the limit of the account.
    pub(crate) const fn without_suggestions(mut self) -> Self {
        self.told.prompt_suggestions = false;
        self
    }

    /// What is started, for the first line.
    pub(crate) fn title(&self) -> String {
        if self.goal == Goal::Latest {
            let project = plain(&self.place.project);
            return format!("Continuing the last chat of {project}");
        }
        let provider = self.settings.provider().display_name();
        format!("Starting {provider} in {}", plain(&self.place.folder))
    }
}
