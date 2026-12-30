//! Minimal, zero-dependency CLI argument parser for `cresocli`.

use std::ffi::OsString;
use std::fmt;

use creso_agents::ProviderId;

use crate::chat_settings::{ChatMode, mode_values};
use crate::client::GOES_ON_ALONE;
use crate::commands::help_list;
use crate::config::args::{self as config_args, ConfigCommand};
use crate::remote::args::{self as remote_args, RemoteCommand};

/// Parsed CLI command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CliAction {
    /// Print help text and exit immediately.
    Help,
    /// Print version text and exit immediately.
    Version,
    /// List installed providers and read-only profile metadata.
    ListProviders,
    /// Install the latest release over this program (`cresocli update`).
    Update,
    /// Show or change settings (`cresocli config`).
    Config(ConfigCommand),
    /// Use the phone app without the editor (`cresocli remote`).
    Remote(RemoteCommand),
    /// Start an interactive chat session in the current directory.
    Chat(ChatOptions),
}

/// Options for starting an interactive chat session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "one switch each")]
pub(crate) struct ChatOptions {
    /// Requested provider ID (`--provider <id>`).
    pub(crate) provider: Option<ProviderId>,
    /// Requested profile ID or label (`--profile <name>`).
    pub(crate) profile: Option<String>,
    /// Requested model ID (`--model <id>`).
    pub(crate) model: Option<String>,
    /// Requested mode (`--mode <mode>`). Without it, the chat starts in Ask.
    pub(crate) mode: Option<ChatMode>,
    /// Requested effort (`--effort <level>`), checked once the agent reports its levels.
    pub(crate) effort: Option<String>,
    /// Force plain-text line mode instead of the interactive TUI.
    pub(crate) plain: bool,
    /// Explicitly opt in to auto-approving unique `AllowOnce` permission requests for this chat.
    pub(crate) skip_permissions: bool,
    /// Enable cross-provider subagent delegation for this chat.
    pub(crate) delegate: bool,
    /// Go on with the last chat of the project (`--continue`).
    pub(crate) go_on: bool,
}

/// Error returned when CLI arguments are invalid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ArgError {
    /// Argument contained invalid UTF-8.
    InvalidUtf8,
    /// Unrecognized flag.
    UnknownFlag(String),
    /// Flag requires a value that was not supplied.
    MissingValue(&'static str),
    /// `--provider` value did not match a known provider.
    UnknownProvider(String),
    /// `--mode` value is no mode.
    UnknownMode(String),
    /// A word after `cresocli config` that is no command.
    UnknownCommand(String),
    /// A word after `cresocli remote` that is no command.
    UnknownRemoteCommand(String),
    /// Unexpected positional argument.
    UnexpectedArgument(String),
    /// The chat to continue has an agent and an account already.
    NotWithContinue(&'static str),
}

impl fmt::Display for ArgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf8 => f.write_str("arguments must be valid UTF-8"),
            Self::UnknownFlag(flag) => write!(f, "unknown flag: {flag}"),
            Self::MissingValue(flag) => write!(f, "missing value for {flag}"),
            Self::UnknownProvider(value) => write!(
                f,
                "unknown provider '{value}' (run `cresocli --list-providers` to see available providers)"
            ),
            Self::UnknownMode(value) => write!(
                f,
                "unknown mode '{value}' (available: {})",
                mode_values(&ChatMode::ALL)
            ),
            Self::UnknownCommand(word) => write!(
                f,
                "unknown command '{word}' (run `cresocli config --help` to see the commands)"
            ),
            Self::UnknownRemoteCommand(word) => write!(
                f,
                "unknown command '{word}' (run `cresocli remote --help` to see the commands)"
            ),
            Self::UnexpectedArgument(arg) => write!(f, "unexpected argument: {arg}"),
            Self::NotWithContinue(flag) => write!(
                f,
                "{flag} cannot be combined with --continue (switch in the chat with /{})",
                flag.trim_start_matches('-')
            ),
        }
    }
}

impl std::error::Error for ArgError {}

/// Parses CLI arguments (excluding `argv[0]`).
///
/// `--help`/`-h` and `--version`/`-V` short-circuit immediately without validating other flags
/// or touching the filesystem, network, or provider CLIs.
pub(crate) fn parse_args<I, S>(args: I) -> Result<CliAction, ArgError>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut iter = args.into_iter();
    let mut list_providers = false;
    let mut opts = ChatOptions::default();
    let mut first = true;

    while let Some(raw) = iter.next() {
        let arg = raw
            .into()
            .into_string()
            .map_err(|_| ArgError::InvalidUtf8)?;
        let is_first = std::mem::replace(&mut first, false);
        match arg.as_str() {
            "update" if is_first => return parse_update(iter),
            "config" if is_first => return config_args::parse(iter).map(CliAction::Config),
            "remote" if is_first => return remote_args::parse(iter).map(CliAction::Remote),
            "-h" | "--help" => return Ok(CliAction::Help),
            "-V" | "--version" => return Ok(CliAction::Version),
            "--list-providers" => list_providers = true,
            "--provider" => {
                let value = next_value(&mut iter, "--provider")?;
                opts.provider = Some(parse_provider(&value)?);
            }
            "--profile" => {
                let value = next_value(&mut iter, "--profile")?;
                opts.profile = Some(value);
            }
            "--model" => {
                let value = next_value(&mut iter, "--model")?;
                opts.model = Some(value);
            }
            "--mode" => {
                let value = next_value(&mut iter, "--mode")?;
                opts.mode = Some(parse_mode(&value)?);
            }
            "--effort" => {
                let value = next_value(&mut iter, "--effort")?;
                opts.effort = Some(value);
            }
            "--plain" => opts.plain = true,
            "--dangerously-skip-permissions" => opts.skip_permissions = true,
            "--delegate" => opts.delegate = true,
            "-c" | "--continue" => opts.go_on = true,
            other => {
                if let Some(value) = other.strip_prefix("--provider=") {
                    opts.provider = Some(parse_provider(value)?);
                } else if let Some(value) = other.strip_prefix("--profile=") {
                    opts.profile = Some(value.to_owned());
                } else if let Some(value) = other.strip_prefix("--model=") {
                    opts.model = Some(value.to_owned());
                } else if let Some(value) = other.strip_prefix("--mode=") {
                    opts.mode = Some(parse_mode(value)?);
                } else if let Some(value) = other.strip_prefix("--effort=") {
                    opts.effort = Some(value.to_owned());
                } else if other.starts_with('-') {
                    return Err(ArgError::UnknownFlag(other.to_owned()));
                } else {
                    return Err(ArgError::UnexpectedArgument(other.to_owned()));
                }
            }
        }
    }

    if opts.go_on {
        let provider = opts.provider.map(|_| "--provider");
        let profile = opts.profile.as_ref().map(|_| "--profile");
        if let Some(flag) = provider.or(profile) {
            return Err(ArgError::NotWithContinue(flag));
        }
    }
    if list_providers {
        Ok(CliAction::ListProviders)
    } else {
        Ok(CliAction::Chat(opts))
    }
}

/// Parses what follows `cresocli update`: nothing but `--help`.
fn parse_update<I, S>(mut rest: I) -> Result<CliAction, ArgError>
where
    I: Iterator<Item = S>,
    S: Into<OsString>,
{
    let Some(raw) = rest.next() else {
        return Ok(CliAction::Update);
    };
    let arg = raw
        .into()
        .into_string()
        .map_err(|_| ArgError::InvalidUtf8)?;
    match arg.as_str() {
        "-h" | "--help" => Ok(CliAction::Help),
        other if other.starts_with('-') => Err(ArgError::UnknownFlag(arg)),
        _ => Err(ArgError::UnexpectedArgument(arg)),
    }
}

fn next_value<I, S>(iter: &mut I, flag: &'static str) -> Result<String, ArgError>
where
    I: Iterator<Item = S>,
    S: Into<OsString>,
{
    let raw = iter.next().ok_or(ArgError::MissingValue(flag))?;
    raw.into().into_string().map_err(|_| ArgError::InvalidUtf8)
}

pub(crate) fn parse_provider(raw: &str) -> Result<ProviderId, ArgError> {
    ProviderId::parse(raw).ok_or_else(|| ArgError::UnknownProvider(raw.to_owned()))
}

fn parse_mode(raw: &str) -> Result<ChatMode, ArgError> {
    ChatMode::parse(raw).ok_or_else(|| ArgError::UnknownMode(raw.to_owned()))
}

/// Help text for `cresocli --help`.
pub(crate) fn help_text() -> String {
    let goes_on = if GOES_ON_ALONE {
        "The editor shows the same chats, and a\nchat goes on when this program ends."
    } else {
        "The editor shows the same chats."
    };
    format!(
        "{USAGE}\n\nStart a CresoEdit agent chat in the current directory. {goes_on}\n\n\
         {OPTIONS_HELP}\n\nIn the chat\n\n{}",
        help_list("  ")
    )
}

const USAGE: &str = "Usage: cresocli [OPTIONS]
       cresocli update
       cresocli config [COMMAND]
       cresocli remote [COMMAND]";

const OPTIONS_HELP: &str = "Commands:
  update                 Install the latest release of cresocli
  config                 Show or change accounts, providers, and delegation
                         (see `cresocli config --help`)
  remote                 Follow and answer your chats from your phone
                         (see `cresocli remote --help`)

Options:
  -h, --help             Print this help message and exit
  -V, --version          Print version information and exit
  -c, --continue         Go on with the last chat of this project
      --list-providers   List installed providers and configured profiles (read-only)
      --provider <id>    Provider ID to start (e.g. codex, claude, cursor, antigravity)
      --profile <name>   Account profile ID or label (read-only lookup)
      --model <id>       Model ID override for the session
      --mode <mode>      Start in ask (default), auto, plan, or full-auto
      --effort <level>   Reasoning effort, one of the levels the model has
      --plain            Use plain-text output instead of the interactive TUI
      --dangerously-skip-permissions
                         Auto-approve unique allow-once permission requests for the messages
                         of this run only (prints a warning and logs every approval; plans
                         still ask)
      --delegate         Enable cross-provider subagent delegation for this chat";

/// Static version text for `cresocli --version` (zero I/O or agent discovery).
pub(crate) fn version_text() -> String {
    format!("cresocli {}", creso_core::APP_VERSION)
}

#[cfg(test)]
mod tests;
