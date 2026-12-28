//! `cresocli config`: shows and changes the settings shared with the CresoEdit app.
//!
//! Only these commands write settings. Each changes the one value it names and leaves the rest
//! of `agents.json` and `config.toml` as it is, also while the app is open.

use std::fmt;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use creso_agents::{AgentError, AgentProfilesConfig};
use creso_core::{AppConfig, ConfigNotice, CoreError, LoadedConfig};

mod accounts;
mod agents;
pub(crate) mod args;
mod providers;

use args::ConfigCommand;

/// Where the settings are stored.
#[derive(Debug, Clone)]
struct SettingsPaths {
    /// `agents.json`: providers, accounts, models.
    agents: PathBuf,
    /// `config.toml`: delegation, update checks.
    config: PathBuf,
    /// The folder with one folder per added account.
    accounts: PathBuf,
}

impl SettingsPaths {
    fn user() -> Self {
        Self {
            agents: AgentProfilesConfig::default_path(),
            config: AppConfig::default_config_path(),
            accounts: AgentProfilesConfig::default_profiles_root(),
        }
    }

    fn read_agents(&self) -> Result<AgentProfilesConfig, ConfigError> {
        AgentProfilesConfig::load_checked(&self.agents)
            .map_err(|err| ConfigError::from(err).in_file(&self.agents))
    }

    fn read_config(&self) -> Result<LoadedConfig, ConfigError> {
        AppConfig::load_checked(&self.config)
            .map_err(|err| ConfigError::from(err).in_file(&self.config))
    }

    fn edit_agents<T>(
        &self,
        change: impl FnOnce(&mut AgentProfilesConfig) -> Result<T, ConfigError>,
    ) -> Result<T, ConfigError> {
        AgentProfilesConfig::edit_file(&self.agents, change)
            .map_err(|err| err.in_file(&self.agents))
    }
}

/// Why a command changed nothing.
#[derive(Debug)]
enum ConfigError {
    /// A value the command cannot use.
    Refused(String),
    /// A settings file could not be read or written, for this reason.
    File(String),
    /// [`Self::File`] with the path of the file.
    NamedFile(PathBuf, String),
    Output(io::Error),
}

impl ConfigError {
    fn refused(reason: impl Into<String>) -> Self {
        Self::Refused(reason.into())
    }

    fn in_file(self, path: &Path) -> Self {
        match self {
            Self::File(reason) => Self::NamedFile(path.to_owned(), reason),
            other => other,
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(reason) | Self::File(reason) => f.write_str(reason),
            Self::NamedFile(path, reason) => {
                write!(
                    f,
                    "cannot use {}: {reason} (the file was not changed)",
                    path.display()
                )
            }
            Self::Output(err) => write!(f, "failed to write output: {err}"),
        }
    }
}

impl From<AgentError> for ConfigError {
    fn from(err: AgentError) -> Self {
        Self::File(match err {
            AgentError::Json(err) => format!("it is not valid ({err})"),
            AgentError::Io(err) => err.to_string(),
            other => other.to_string(),
        })
    }
}

impl From<CoreError> for ConfigError {
    fn from(err: CoreError) -> Self {
        Self::File(ConfigNotice::reason(&err))
    }
}

impl From<io::Error> for ConfigError {
    fn from(err: io::Error) -> Self {
        Self::Output(err)
    }
}

/// Runs `cresocli config …` on the user's settings.
pub(crate) fn run(command: ConfigCommand, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    match execute(command, &SettingsPaths::user(), out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            let _ = writeln!(err, "error: {failure}");
            ExitCode::FAILURE
        }
    }
}

fn execute(
    command: ConfigCommand,
    paths: &SettingsPaths,
    out: &mut dyn Write,
) -> Result<(), ConfigError> {
    match command {
        ConfigCommand::Help => Ok(writeln!(out, "{HELP}")?),
        ConfigCommand::Show => show(paths, out),
        ConfigCommand::Account(command) => accounts::execute(command, paths, out),
        ConfigCommand::Provider(command) => providers::execute(command, paths, out),
        ConfigCommand::Delegation(command) => agents::execute(command, paths, out),
    }
}

fn show(paths: &SettingsPaths, out: &mut dyn Write) -> Result<(), ConfigError> {
    let profiles = paths.read_agents()?;
    let loaded = paths.read_config()?;
    writeln!(out, "Settings files, shared with the CresoEdit app:")?;
    for path in [&paths.agents, &paths.config] {
        let state = if path.exists() {
            ""
        } else {
            "  (not created yet)"
        };
        writeln!(out, "  {}{state}", path.display())?;
    }
    if let Some(notice) = &loaded.notice {
        writeln!(
            out,
            "  {}",
            crate::sanitize::sanitize_line(&notice.message())
        )?;
    }
    writeln!(out)?;
    providers::write_list(&profiles, out)?;
    writeln!(out)?;
    writeln!(out, "Accounts (* active):")?;
    accounts::write_list(&profiles, None, out)?;
    writeln!(out)?;
    agents::write_list(&loaded.config.agent_delegation, &profiles, out)?;
    writeln!(out)?;
    writeln!(
        out,
        "Check for updates automatically: {} (auto_check_updates in config.toml)",
        on_off(loaded.config.auto_check_updates)
    )?;
    Ok(())
}

const fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// A model ID as the user typed it.
fn valid_model(raw: &str) -> Result<String, ConfigError> {
    const MAX_LEN: usize = 128;
    let model = raw.trim();
    if model.is_empty() || model.len() > MAX_LEN || model.chars().any(char::is_control) {
        return Err(ConfigError::refused(format!(
            "a model ID has 1 to {MAX_LEN} characters on one line"
        )));
    }
    Ok(model.to_owned())
}

/// Static help text for `cresocli config --help`.
const HELP: &str = "Usage: cresocli config [COMMAND]

Show or change the settings that cresocli shares with the CresoEdit app.
Without a command, print them and where they are stored.

Accounts:
  account list [provider]               List the accounts
  account add <provider> <name>         Add an account and make it the active one
  account login <provider> [account]    Sign in with the provider's own CLI
  account use <provider> <account>      Make an account the active one
  account remove <provider> <account>   Remove an account

Providers:
  provider list                         List the providers
  provider enable <provider>            Turn a provider on
  provider disable <provider>           Turn a provider off
  provider default <provider>           Start new chats with this provider
  provider model <provider> <model>     Start new chats with this model
                                        (\"default\": the provider's own choice)

Delegation (used by `cresocli --delegate` and the app):
  delegation on | off                   Let chats hand subtasks to other agents
  delegation list                       List the allowed agents
  delegation add <provider> [options]   Allow an agent
  delegation set <agent> [options]      Change an allowed agent
  delegation remove <agent>             Remove an allowed agent

  <agent> is its number in the list, or its provider if only one agent has it.

  --account <account>   Account (\"active\": always the provider's active one)
  --model <model>       Model (\"default\": the provider's own choice)
  --role <role>         Role such as fast, review, explore, implement, or docs;
                        repeat it for several (with set, replaces all roles)
  --no-roles            Remove all roles
  --provider <provider> Change the provider (set only)
  --enable, --disable   Turn a single agent on or off (set only)

<account> is the ID or the name of an account.";

#[cfg(test)]
mod tests;
