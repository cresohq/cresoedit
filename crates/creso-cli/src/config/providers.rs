//! `cresocli config provider`: which providers are on, and the defaults of new chats.

use std::io::{self, Write};

use creso_agents::{ALL_PROVIDERS, AgentProfilesConfig, ProviderId};

use super::args::ProviderCommand;
use super::{ConfigError, SettingsPaths, on_off, valid_model};
use crate::sanitize::sanitize_line;

pub(super) fn execute(
    command: ProviderCommand,
    paths: &SettingsPaths,
    out: &mut dyn Write,
) -> Result<(), ConfigError> {
    match command {
        ProviderCommand::List => write_list(&paths.read_agents()?, out)?,
        ProviderCommand::Enable(provider) => {
            paths.edit_agents(|config| {
                config.set_provider_enabled(provider, true);
                Ok(())
            })?;
            writeln!(out, "{} is on.", provider.display_name())?;
        }
        ProviderCommand::Disable(provider) => {
            paths.edit_agents(|config| disable(config, provider))?;
            writeln!(out, "{} is off.", provider.display_name())?;
        }
        ProviderCommand::Default(provider) => {
            paths.edit_agents(|config| {
                if !config.is_provider_enabled(provider) {
                    return Err(ConfigError::refused(format!(
                        "{} is off. Turn it on first with `cresocli config provider enable {}`.",
                        provider.display_name(),
                        provider.as_str()
                    )));
                }
                config.set_default_provider(provider);
                Ok(())
            })?;
            writeln!(out, "New chats start with {}.", provider.display_name())?;
        }
        ProviderCommand::Model(provider, None) => {
            paths.edit_agents(|config| {
                config.clear_preferred_model(provider);
                Ok(())
            })?;
            writeln!(
                out,
                "New {} chats start with the model its CLI picks.{PROJECT_MODEL}",
                provider.display_name()
            )?;
        }
        ProviderCommand::Model(provider, Some(model)) => {
            let model = valid_model(&model)?;
            paths.edit_agents(|config| {
                config.set_preferred_model(provider, model.as_str());
                Ok(())
            })?;
            writeln!(
                out,
                "New {} chats start with the model {model}.{PROJECT_MODEL}",
                provider.display_name()
            )?;
        }
    }
    Ok(())
}

/// The app remembers the last model per project, and that one goes first.
const PROJECT_MODEL: &str =
    " In a project where you picked another model in the app, that one stays.";

fn disable(config: &mut AgentProfilesConfig, provider: ProviderId) -> Result<(), ConfigError> {
    if !config.is_provider_enabled(provider) {
        return Ok(());
    }
    if config.default_provider == provider {
        return Err(ConfigError::refused(format!(
            "{} is the default provider. Pick another one first with `cresocli config provider default <provider>`.",
            provider.display_name()
        )));
    }
    if config.enabled_providers().count() <= 1 {
        return Err(ConfigError::refused(format!(
            "{} is the only provider that is on",
            provider.display_name()
        )));
    }
    config.set_provider_enabled(provider, false);
    Ok(())
}

pub(super) fn write_list(config: &AgentProfilesConfig, out: &mut dyn Write) -> io::Result<()> {
    writeln!(out, "Providers (* default):")?;
    for provider in ALL_PROVIDERS {
        let marker = if config.default_provider == provider {
            "*"
        } else {
            " "
        };
        write!(
            out,
            "  {:<12} {marker} {}",
            provider.as_str(),
            on_off(config.is_provider_enabled(provider))
        )?;
        if let Some(model) = config.preferred_model(provider) {
            let gap = if config.is_provider_enabled(provider) {
                "   "
            } else {
                "  "
            };
            write!(out, "{gap}model {}", sanitize_line(model))?;
        }
        writeln!(out)?;
    }
    Ok(())
}
