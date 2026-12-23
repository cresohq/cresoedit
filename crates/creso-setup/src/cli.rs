//! The command line of `cresoedit-setup.exe`, and what a finished run does with CresoEdit and the
//! console window.

use std::path::PathBuf;

use creso_setup::{Manifest, SETUP_VERSION};

#[cfg(test)]
mod tests;

const USAGE: &str = "\
CresoEdit Setup

Usage:
  cresoedit-setup [install] [options]   Install or upgrade CresoEdit for the current user
  uninstall.exe uninstall [options]     Remove CresoEdit (user data in %APPDATA%\\cresoedit stays)

Install options:
  --explorer / --no-explorer   Add or remove \"Open with CresoEdit\" in the Explorer menu
  --path / --no-path           Add or remove CresoEdit's bin folder in your PATH
  --allow-downgrade            Install over a newer version
  --launch / --no-launch       Start CresoEdit afterwards or not (default: start it, except with
                               --quiet or --sandbox)
Without these options setup asks about both integrations; Enter means yes, or your earlier choice
on an upgrade. With --quiet they stay off, or as they were.

Update options (CresoEdit starts these itself):
  --update                     Upgrade the existing install once CresoEdit has exited; implies
                               --quiet and never installs fresh or downgrades
  --restart                    Start CresoEdit afterwards (the previous version if the update failed)
  --result <file>              Write the outcome as JSON for CresoEdit to show

Common options:
  --quiet                      Ask nothing, print only errors and warnings
  --pause                      Wait for Enter before closing (without arguments, setup waits only
                               after an error or a warning)
  --sandbox <dir>              Put everything, including a registry file, into <dir> (for tests);
                               CresoEdit started from there still uses your real settings
  --version, --help
";

/// The command line.
#[derive(Debug, Default)]
pub(crate) struct Args {
    pub(crate) action: Action,
    pub(crate) explorer: Option<bool>,
    pub(crate) path: Option<bool>,
    pub(crate) allow_downgrade: bool,
    pub(crate) quiet: bool,
    /// When to wait for Enter at the end.
    pause: Pause,
    /// `--launch` or `--no-launch`.
    launch: Option<bool>,
    pub(crate) sandbox: Option<PathBuf>,
    pub(crate) update: UpdateArgs,
}

/// When the console window stays open until Enter.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Pause {
    #[default]
    Never,
    /// Started without arguments, as by a double-click: the window closes with setup.
    OnProblem,
    /// `--pause`.
    Always,
}

/// The options of update mode.
#[derive(Debug, Default)]
pub(crate) struct UpdateArgs {
    /// `--update`.
    pub(crate) enabled: bool,
    /// `--restart`.
    pub(crate) restart: bool,
    /// `--result <file>`.
    pub(crate) result: Option<PathBuf>,
}

/// Whether to install or uninstall.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    #[default]
    Install,
    Uninstall,
}

/// What `main` does.
pub(crate) enum Command {
    Run(Args),
    Print(&'static str),
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Everything worked and there is nothing left to read.
    Done,
    /// It worked, but the console shows something the user should read.
    Warned,
    /// Nothing was installed or removed, or not completely.
    Failed,
}

impl Args {
    /// Whether to start CresoEdit now: after an install or upgrade that worked, by default only
    /// when setup was not told to be quiet. Not for a sandbox: CresoEdit itself has none and
    /// would open the user's real settings and chats.
    pub(crate) fn starts_app(&self, outcome: Outcome) -> bool {
        self.action == Action::Install
            && !self.update.enabled
            && outcome != Outcome::Failed
            && self
                .launch
                .unwrap_or_else(|| !self.quiet && self.sandbox.is_none())
    }

    /// Whether to wait for Enter before the console window closes.
    pub(crate) fn waits_for_enter(&self, outcome: Outcome) -> bool {
        !self.quiet
            && match self.pause {
                Pause::Never => false,
                Pause::OnProblem => outcome != Outcome::Done,
                Pause::Always => true,
            }
    }
}

/// The answer Enter gives to a question about an integration: yes on a new install, on an
/// upgrade what the install record `before` says.
pub(crate) fn default_answer(
    before: Option<&Manifest>,
    chosen: impl Fn(&Manifest) -> bool,
) -> bool {
    before.is_none_or(chosen)
}

/// Reads the command line.
///
/// # Errors
///
/// The message for an unknown option or a combination that makes no sense.
pub(crate) fn parse(args: impl IntoIterator<Item = String>) -> Result<Command, String> {
    let mut args = args.into_iter().peekable();
    let mut parsed = Args {
        pause: if args.peek().is_none() {
            Pause::OnProblem
        } else {
            Pause::Never
        },
        ..Args::default()
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "install" => parsed.action = Action::Install,
            "uninstall" => parsed.action = Action::Uninstall,
            "--explorer" => parsed.explorer = Some(true),
            "--no-explorer" => parsed.explorer = Some(false),
            "--path" => parsed.path = Some(true),
            "--no-path" => parsed.path = Some(false),
            "--launch" | "--no-launch" => {
                let launch = arg == "--launch";
                if parsed.launch.is_some_and(|earlier| earlier != launch) {
                    return Err("--launch and --no-launch exclude each other. See --help.".into());
                }
                parsed.launch = Some(launch);
            }
            "--allow-downgrade" => parsed.allow_downgrade = true,
            "--quiet" | "/S" => parsed.quiet = true,
            "--pause" => parsed.pause = Pause::Always,
            "--sandbox" => {
                parsed.sandbox = Some(args.next().ok_or("--sandbox needs a folder")?.into());
            }
            "--update" => {
                parsed.update.enabled = true;
                parsed.quiet = true;
            }
            "--restart" => parsed.update.restart = true,
            "--result" => {
                parsed.update.result = Some(args.next().ok_or("--result needs a file")?.into());
            }
            "--version" => return Ok(Command::Print(SETUP_VERSION)),
            "--help" | "-h" | "/?" => return Ok(Command::Print(USAGE)),
            other => return Err(format!("Unknown argument {other}. See --help.")),
        }
    }
    let update = &parsed.update;
    if (update.restart || update.result.is_some()) && !update.enabled {
        return Err("--restart and --result need --update. See --help.".into());
    }
    if update.enabled && parsed.action == Action::Uninstall {
        return Err("--update only installs. See --help.".into());
    }
    if parsed.launch.is_some() && (update.enabled || parsed.action == Action::Uninstall) {
        return Err(
            "--launch and --no-launch only go with an install; --update has --restart. See --help."
                .into(),
        );
    }
    if update.enabled {
        parsed.pause = Pause::Never;
    }
    Ok(Command::Run(parsed))
}
