//! `cresocli config account`: lists, adds, removes, picks, and signs in to accounts.

use std::io::{self, Write};
use std::path::PathBuf;

use creso_agents::{
    ALL_PROVIDERS, AccountProfile, AgentProfilesConfig, ProviderId, resolve_binary, terminal_login,
};

use super::args::AccountCommand;
use super::{ConfigError, SettingsPaths};
use crate::providers::resolve_profile;
use crate::sanitize::sanitize_line;

pub(super) fn execute(
    command: AccountCommand,
    paths: &SettingsPaths,
    out: &mut dyn Write,
) -> Result<(), ConfigError> {
    match command {
        AccountCommand::List(provider) => write_list(&paths.read_agents()?, provider, out)?,
        AccountCommand::Add { provider, name } => {
            let added = paths.edit_agents(|config| add(config, provider, &name, paths))?;
            writeln!(
                out,
                "Added the {} account {} and made it the active one. Sign in with `cresocli config account login {} {}`.",
                provider.display_name(),
                describe(&added),
                provider.as_str(),
                added.id
            )?;
        }
        AccountCommand::Remove { provider, account } => {
            let removed = paths.edit_agents(|config| {
                let profile = find(config, provider, &account)?;
                config
                    .remove_profile(&profile.id)
                    .map_err(|err| refused(&err))?;
                Ok(profile)
            })?;
            writeln!(
                out,
                "Removed the {} account {}.",
                provider.display_name(),
                describe(&removed)
            )?;
            if let Some(folder) = removed.config_dir.filter(|folder| folder.exists()) {
                writeln!(
                    out,
                    "Its sign-in and history stay in {} until you delete that folder.",
                    folder.display()
                )?;
            }
        }
        AccountCommand::Use { provider, account } => {
            let active = paths.edit_agents(|config| {
                let profile = find(config, provider, &account)?;
                config
                    .set_active_profile(provider, &profile.id)
                    .map_err(|err| refused(&err))?;
                Ok(profile)
            })?;
            writeln!(
                out,
                "New {} chats use the account {}.",
                provider.display_name(),
                describe(&active)
            )?;
        }
        AccountCommand::Login { provider, account } => {
            login(&paths.read_agents()?, provider, account.as_deref(), out)?;
        }
    }
    Ok(())
}

pub(super) fn write_list(
    config: &AgentProfilesConfig,
    only: Option<ProviderId>,
    out: &mut dyn Write,
) -> io::Result<()> {
    for provider in ALL_PROVIDERS {
        if only.is_some_and(|only| only != provider) {
            continue;
        }
        let active = config.active_profile(provider).map(|profile| &profile.id);
        for profile in config.profiles_for(provider) {
            let marker = if Some(&profile.id) == active {
                "*"
            } else {
                " "
            };
            write!(
                out,
                "  {:<12} {marker} {}",
                provider.as_str(),
                describe(profile)
            )?;
            if profile.uses_api_key() {
                write!(out, "  API key")?;
            } else if let Some(hint) = &profile.account_hint {
                write!(out, "  {}", sanitize_line(hint))?;
            }
            writeln!(out)?;
        }
    }
    Ok(())
}

/// The account the user means by its ID or name.
pub(super) fn find(
    config: &AgentProfilesConfig,
    provider: ProviderId,
    account: &str,
) -> Result<AccountProfile, ConfigError> {
    resolve_profile(config, provider, Some(account))
        .map_err(ConfigError::Refused)?
        .ok_or_else(|| ConfigError::refused(format!("no account called '{account}'")))
}

/// `claude-work (Work)`.
pub(super) fn describe(profile: &AccountProfile) -> String {
    sanitize_line(&format!("{} ({})", profile.id, profile.label))
}

fn add(
    config: &mut AgentProfilesConfig,
    provider: ProviderId,
    name: &str,
    paths: &SettingsPaths,
) -> Result<AccountProfile, ConfigError> {
    let name = name.trim();
    if name.chars().any(char::is_control) {
        return Err(ConfigError::refused("an account name is a single line"));
    }
    if !provider.supports_isolated_profiles() {
        return Err(ConfigError::refused(format!(
            "{} has a single sign-in; change it with `cresocli config account login {}`",
            provider.display_name(),
            provider.as_str()
        )));
    }
    // The name finds the account later, so two may not share one.
    if let Some(taken) = config
        .profiles_for(provider)
        .into_iter()
        .find(|profile| profile.label.eq_ignore_ascii_case(name) || profile.id == name)
    {
        return Err(ConfigError::refused(format!(
            "{} already has the account {}",
            provider.display_name(),
            describe(taken)
        )));
    }
    config
        .add_isolated_profile(provider, name, &paths.accounts)
        .map_err(|err| refused(&err))
}

fn refused(err: &impl ToString) -> ConfigError {
    ConfigError::refused(err.to_string())
}

/// Runs the sign-in of the provider's own CLI in this terminal.
fn login(
    config: &AgentProfilesConfig,
    provider: ProviderId,
    account: Option<&str>,
    out: &mut dyn Write,
) -> Result<(), ConfigError> {
    let profile = resolve_profile(config, provider, account).map_err(ConfigError::Refused)?;
    if let Some(profile) = profile.as_ref().filter(|profile| profile.is_model_server()) {
        return Err(ConfigError::refused(format!(
            "{} is a model server and needs no sign-in",
            describe(profile)
        )));
    }
    let custom = config.custom_binaries.get(&provider).map(PathBuf::as_path);
    let binary = resolve_binary(provider, custom).ok_or_else(|| {
        ConfigError::refused(format!(
            "{} CLI is not installed (run `cresocli --list-providers` to check)",
            provider.display_name()
        ))
    })?;
    let login = terminal_login(provider, &binary, profile.as_ref());
    if let Some(profile) = &profile {
        writeln!(
            out,
            "Signing in to the {} account {}.",
            provider.display_name(),
            describe(profile)
        )?;
    }
    if let Some(hint) = login.hint {
        writeln!(out, "{hint}")?;
    }
    out.flush()?;
    let mut failure = String::from("nothing to run");
    for mut command in login.commands {
        match command.status() {
            Ok(status) if status.success() => return Ok(()),
            Ok(status) => failure = status.to_string(),
            Err(err) => failure = err.to_string(),
        }
    }
    Err(ConfigError::refused(format!(
        "the sign-in of {} did not finish ({failure})",
        provider.display_name()
    )))
}
