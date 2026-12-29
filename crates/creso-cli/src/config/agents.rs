//! `cresocli config delegation`: whether chats may delegate, and to which agents.

use std::io::{self, Write};

use creso_agents::{AgentProfilesConfig, ProviderId};
use creso_core::agent_delegation::{
    AgentDelegationSettings, BUILTIN_ROLES, DelegationTarget, MAX_ROLES, MAX_TARGETS,
    normalize_role,
};
use creso_core::edit_agent_delegation;

use super::args::{AgentOptions, DelegationCommand};
use super::{ConfigError, SettingsPaths, accounts, on_off, valid_model};
use crate::sanitize::sanitize_line;

pub(super) fn execute(
    command: DelegationCommand,
    paths: &SettingsPaths,
    out: &mut dyn Write,
) -> Result<(), ConfigError> {
    let done = match command {
        DelegationCommand::List => {
            let delegation = paths.read_config()?.config.agent_delegation;
            return Ok(write_list(&delegation, &paths.read_agents()?, out)?);
        }
        DelegationCommand::Enable(enabled) => {
            let missing = edit(paths, |settings| {
                settings.enabled = enabled;
                Ok(enabled && !settings.is_active())
            })?;
            let hint = if missing {
                " No agent is allowed yet: add one with `cresocli config delegation add <provider>`."
            } else {
                ""
            };
            format!("Delegation is {}.{hint}", on_off(enabled))
        }
        DelegationCommand::Add(provider, options) => {
            let profiles = paths.read_agents()?;
            let (agent, enabled) = edit(paths, |settings| {
                let mut target = DelegationTarget::new(provider.as_str(), None);
                apply(&mut target, &options, settings, &profiles)?;
                ensure_new(settings, &target, None)?;
                if settings.targets.len() >= MAX_TARGETS {
                    return Err(ConfigError::refused(format!(
                        "at most {MAX_TARGETS} agents can be allowed"
                    )));
                }
                let agent = describe(&target);
                settings.targets.push(target);
                Ok((agent, settings.enabled))
            })?;
            let hint = if enabled {
                ""
            } else {
                " Delegation is off: turn it on with `cresocli config delegation on`."
            };
            format!("Chats may delegate to {agent}.{hint}")
        }
        DelegationCommand::Set(agent, options) => {
            let profiles = paths.read_agents()?;
            let agent = edit(paths, |settings| {
                let index = position(settings, &agent)?;
                let mut target = settings
                    .targets
                    .get(index)
                    .cloned()
                    .ok_or_else(|| no_agent(&agent))?;
                apply(&mut target, &options, settings, &profiles)?;
                ensure_new(settings, &target, Some(index))?;
                let agent = describe(&target);
                if let Some(slot) = settings.targets.get_mut(index) {
                    *slot = target;
                }
                Ok(agent)
            })?;
            format!("Changed the agent to {agent}.")
        }
        DelegationCommand::Remove(agent) => {
            let removed = edit(paths, |settings| {
                let index = position(settings, &agent)?;
                Ok(describe(&settings.targets.remove(index)))
            })?;
            format!("Chats may no longer delegate to {removed}.")
        }
    };
    Ok(writeln!(out, "{done}")?)
}

fn edit<T>(
    paths: &SettingsPaths,
    change: impl FnOnce(&mut AgentDelegationSettings) -> Result<T, ConfigError>,
) -> Result<T, ConfigError> {
    edit_agent_delegation(&paths.config, change).map_err(|err| err.in_file(&paths.config))
}

pub(super) fn write_list(
    settings: &AgentDelegationSettings,
    profiles: &AgentProfilesConfig,
    out: &mut dyn Write,
) -> io::Result<()> {
    writeln!(
        out,
        "Delegation: {} (at most {} at a time, {} minutes each)",
        on_off(settings.enabled),
        settings.max_parallel,
        settings.timeout_minutes
    )?;
    if settings.targets.is_empty() {
        return writeln!(out, "  No agent is allowed yet.");
    }
    for (index, target) in settings.targets.iter().enumerate() {
        write!(out, "  {}. {}", index + 1, describe(target))?;
        if !target.enabled {
            write!(out, "  (off)")?;
        }
        if let Some(problem) = problem(target, profiles) {
            write!(out, "  ({problem})")?;
        }
        writeln!(out)?;
    }
    Ok(())
}

/// Why chats cannot use an allowed agent.
fn problem(target: &DelegationTarget, profiles: &AgentProfilesConfig) -> Option<&'static str> {
    let Some(provider) = ProviderId::parse(&target.provider) else {
        return Some("unknown provider");
    };
    if !profiles.is_provider_enabled(provider) {
        return Some("the provider is off");
    }
    let account = target.profile.as_deref()?;
    let known = profiles
        .profiles_for(provider)
        .iter()
        .any(|profile| profile.id == account);
    (!known).then_some("the account was removed")
}

/// `claude, account claude-work, model opus, roles review`.
fn describe(target: &DelegationTarget) -> String {
    let mut text = format!(
        "{}, account {}, model {}",
        target.provider,
        target.profile.as_deref().unwrap_or("active"),
        target.model.as_deref().unwrap_or("default")
    );
    if let Some(effort) = &target.effort {
        text.push_str(", effort ");
        text.push_str(&effort.value);
    }
    if !target.roles.is_empty() {
        text.push_str(", roles ");
        text.push_str(&target.roles.join(" "));
    }
    sanitize_line(&text)
}

/// The place of the agent the user means by its number or provider.
fn position(settings: &AgentDelegationSettings, agent: &str) -> Result<usize, ConfigError> {
    if let Ok(number) = agent.parse::<usize>() {
        return number
            .checked_sub(1)
            .filter(|index| *index < settings.targets.len())
            .ok_or_else(|| no_agent(agent));
    }
    let provider = ProviderId::parse(agent).map_or(agent, |provider| provider.as_str());
    let mut matches = settings
        .targets
        .iter()
        .enumerate()
        .filter(|(_, target)| target.provider == provider);
    match (matches.next(), matches.next()) {
        (Some((index, _)), None) => Ok(index),
        (Some(_), Some(_)) => Err(ConfigError::refused(format!(
            "several agents of {provider} are allowed; use the number from `cresocli config delegation list`"
        ))),
        (None, _) => Err(no_agent(agent)),
    }
}

fn no_agent(agent: &str) -> ConfigError {
    ConfigError::refused(format!(
        "no allowed agent '{agent}' (see `cresocli config delegation list`)"
    ))
}

fn ensure_new(
    settings: &AgentDelegationSettings,
    target: &DelegationTarget,
    own: Option<usize>,
) -> Result<(), ConfigError> {
    let known = settings
        .targets
        .iter()
        .enumerate()
        .any(|(index, known)| Some(index) != own && known.same_agent(target));
    if known {
        return Err(ConfigError::refused(format!(
            "{} is already allowed",
            describe(target)
        )));
    }
    Ok(())
}

fn apply(
    target: &mut DelegationTarget,
    options: &AgentOptions,
    settings: &AgentDelegationSettings,
    profiles: &AgentProfilesConfig,
) -> Result<(), ConfigError> {
    if let Some(provider) = options.provider
        && provider.as_str() != target.provider
    {
        // Accounts, models, and efforts belong to the old provider.
        provider.as_str().clone_into(&mut target.provider);
        target.profile = None;
        target.model = None;
        target.effort = None;
    }
    if let Some(account) = &options.account {
        let provider = ProviderId::parse(&target.provider)
            .ok_or_else(|| ConfigError::refused("this version does not know the provider"))?;
        target.profile = account
            .name()
            .map(|account| accounts::find(profiles, provider, account))
            .transpose()?
            .map(|profile| profile.id);
    }
    if let Some(model) = &options.model {
        target.model = model.name().map(valid_model).transpose()?;
    }
    if let Some(roles) = &options.roles {
        target.roles = valid_roles(roles, settings)?;
    }
    if let Some(enabled) = options.enabled {
        target.enabled = enabled;
    }
    Ok(())
}

fn valid_roles(
    raw: &[String],
    settings: &AgentDelegationSettings,
) -> Result<Vec<String>, ConfigError> {
    let known: Vec<&str> = BUILTIN_ROLES
        .iter()
        .map(|(name, _, _)| *name)
        .chain(settings.roles.iter().map(|role| role.name.as_str()))
        .collect();
    let mut roles: Vec<String> = Vec::new();
    for role in raw {
        let name = role.trim().to_ascii_lowercase();
        if normalize_role(&name).as_deref() != Some(name.as_str())
            || !known.contains(&name.as_str())
        {
            return Err(ConfigError::refused(format!(
                "unknown role '{role}' (available: {})",
                known.join(", ")
            )));
        }
        if !roles.contains(&name) {
            roles.push(name);
        }
    }
    if roles.len() > MAX_ROLES {
        return Err(ConfigError::refused(format!(
            "an agent has at most {MAX_ROLES} roles"
        )));
    }
    Ok(roles)
}
