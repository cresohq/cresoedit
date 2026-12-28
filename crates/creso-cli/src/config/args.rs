//! Parses what follows `cresocli config`.

use std::ffi::OsString;

use creso_agents::ProviderId;

use crate::args::{ArgError, parse_provider};

/// A `cresocli config` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ConfigCommand {
    /// Print the commands.
    Help,
    /// Print the settings and where they are stored.
    Show,
    /// Accounts of the providers.
    Account(AccountCommand),
    /// Which providers are on, and the defaults of new chats.
    Provider(ProviderCommand),
    /// Delegation and its allowed agents.
    Delegation(DelegationCommand),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AccountCommand {
    List(Option<ProviderId>),
    Add {
        provider: ProviderId,
        name: String,
    },
    Remove {
        provider: ProviderId,
        account: String,
    },
    Use {
        provider: ProviderId,
        account: String,
    },
    Login {
        provider: ProviderId,
        account: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProviderCommand {
    List,
    Enable(ProviderId),
    Disable(ProviderId),
    Default(ProviderId),
    /// `None` forgets the model, so the provider's CLI picks one.
    Model(ProviderId, Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DelegationCommand {
    List,
    Enable(bool),
    Add(ProviderId, AgentOptions),
    Set(String, AgentOptions),
    Remove(String),
}

/// A name, or the word that leaves the choice to the active account or the provider's CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Pick {
    Automatic,
    Named(String),
}

impl Pick {
    fn new(value: String, automatic: &str) -> Self {
        unless(value, automatic).map_or(Self::Automatic, Self::Named)
    }

    pub(crate) fn name(&self) -> Option<&str> {
        match self {
            Self::Automatic => None,
            Self::Named(name) => Some(name),
        }
    }
}

/// The options of `delegation add` and `delegation set`; `None` where one is missing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct AgentOptions {
    pub(crate) provider: Option<ProviderId>,
    /// [`Pick::Automatic`]: always the active account.
    pub(crate) account: Option<Pick>,
    /// [`Pick::Automatic`]: the provider's default model.
    pub(crate) model: Option<Pick>,
    pub(crate) roles: Option<Vec<String>>,
    pub(crate) enabled: Option<bool>,
}

/// Parses the words after `config`.
pub(crate) fn parse<I, S>(rest: I) -> Result<ConfigCommand, ArgError>
where
    I: Iterator<Item = S>,
    S: Into<OsString>,
{
    let words = rest
        .map(|word| word.into().into_string().map_err(|_| ArgError::InvalidUtf8))
        .collect::<Result<Vec<String>, _>>()?;
    if words.iter().any(|word| word == "-h" || word == "--help") {
        return Ok(ConfigCommand::Help);
    }
    let mut words = Words(words.into_iter());
    let Some(topic) = words.0.next() else {
        return Ok(ConfigCommand::Show);
    };
    let command = match topic.as_str() {
        "account" => ConfigCommand::Account(account(&mut words)?),
        "provider" => ConfigCommand::Provider(provider(&mut words)?),
        "delegation" => ConfigCommand::Delegation(delegation(&mut words)?),
        _ => return Err(unknown(topic)),
    };
    words.end()?;
    Ok(command)
}

fn account(words: &mut Words) -> Result<AccountCommand, ArgError> {
    let Some(verb) = words.0.next() else {
        return Ok(AccountCommand::List(None));
    };
    Ok(match verb.as_str() {
        "list" => AccountCommand::List(words.optional_provider()?),
        "add" => AccountCommand::Add {
            provider: words.provider()?,
            name: words.required("<name>")?,
        },
        "remove" => AccountCommand::Remove {
            provider: words.provider()?,
            account: words.required("<account>")?,
        },
        "use" => AccountCommand::Use {
            provider: words.provider()?,
            account: words.required("<account>")?,
        },
        "login" => AccountCommand::Login {
            provider: words.provider()?,
            account: words.optional()?,
        },
        _ => return Err(unknown(verb)),
    })
}

fn provider(words: &mut Words) -> Result<ProviderCommand, ArgError> {
    let Some(verb) = words.0.next() else {
        return Ok(ProviderCommand::List);
    };
    Ok(match verb.as_str() {
        "list" => ProviderCommand::List,
        "enable" => ProviderCommand::Enable(words.provider()?),
        "disable" => ProviderCommand::Disable(words.provider()?),
        "default" => ProviderCommand::Default(words.provider()?),
        "model" => ProviderCommand::Model(
            words.provider()?,
            unless(words.required("<model>")?, "default"),
        ),
        _ => return Err(unknown(verb)),
    })
}

fn delegation(words: &mut Words) -> Result<DelegationCommand, ArgError> {
    let Some(verb) = words.0.next() else {
        return Ok(DelegationCommand::List);
    };
    Ok(match verb.as_str() {
        "list" => DelegationCommand::List,
        "on" => DelegationCommand::Enable(true),
        "off" => DelegationCommand::Enable(false),
        "add" => DelegationCommand::Add(words.provider()?, words.agent_options(false)?),
        "set" => {
            let agent = words.required("<agent>")?;
            let options = words.agent_options(true)?;
            if options == AgentOptions::default() {
                return Err(ArgError::MissingValue("set (nothing to change)"));
            }
            DelegationCommand::Set(agent, options)
        }
        "remove" => DelegationCommand::Remove(words.required("<agent>")?),
        _ => return Err(unknown(verb)),
    })
}

fn unknown(word: String) -> ArgError {
    if word.starts_with('-') {
        ArgError::UnknownFlag(word)
    } else {
        ArgError::UnknownCommand(word)
    }
}

/// `None` for the word that stands for "no choice of my own".
fn unless(value: String, keyword: &str) -> Option<String> {
    (value != keyword).then_some(value)
}

struct Words(std::vec::IntoIter<String>);

impl Words {
    fn optional(&mut self) -> Result<Option<String>, ArgError> {
        match self.0.next() {
            Some(word) if word.starts_with('-') => Err(ArgError::UnknownFlag(word)),
            word => Ok(word),
        }
    }

    fn required(&mut self, name: &'static str) -> Result<String, ArgError> {
        self.optional()?.ok_or(ArgError::MissingValue(name))
    }

    fn provider(&mut self) -> Result<ProviderId, ArgError> {
        parse_provider(&self.required("<provider>")?)
    }

    fn optional_provider(&mut self) -> Result<Option<ProviderId>, ArgError> {
        self.optional()?.as_deref().map(parse_provider).transpose()
    }

    fn end(&mut self) -> Result<(), ArgError> {
        self.optional()?
            .map_or(Ok(()), |word| Err(ArgError::UnexpectedArgument(word)))
    }

    /// Reads `--account`, `--model`, `--role`, and `--no-roles`, and for an existing agent
    /// (`change`) also `--provider`, `--enable`, and `--disable`.
    fn agent_options(&mut self, change: bool) -> Result<AgentOptions, ArgError> {
        let mut options = AgentOptions::default();
        while let Some(word) = self.0.next() {
            let (flag, inline) = match word.split_once('=') {
                Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_owned())),
                _ => (word.as_str(), None),
            };
            let mut value = |name: &'static str| {
                inline
                    .clone()
                    .or_else(|| self.0.next())
                    .ok_or(ArgError::MissingValue(name))
            };
            match flag {
                "--account" => {
                    options.account = Some(Pick::new(value("--account")?, "active"));
                }
                "--model" => options.model = Some(Pick::new(value("--model")?, "default")),
                "--role" => {
                    let role = value("--role")?;
                    options.roles.get_or_insert_default().push(role);
                }
                "--no-roles" if inline.is_none() => options.roles = Some(Vec::new()),
                "--provider" if change => {
                    options.provider = Some(parse_provider(&value("--provider")?)?);
                }
                "--enable" if change && inline.is_none() => options.enabled = Some(true),
                "--disable" if change && inline.is_none() => options.enabled = Some(false),
                _ if flag.starts_with('-') => return Err(ArgError::UnknownFlag(word)),
                _ => return Err(ArgError::UnexpectedArgument(word)),
            }
        }
        Ok(options)
    }
}

#[cfg(test)]
mod tests;
