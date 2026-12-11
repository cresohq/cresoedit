//! Finds and starts the user's terminal emulator on Linux.
//!
//! There is no single way to ask a Linux desktop for "the terminal", so the candidates are tried
//! in order: `$TERMINAL`, the launchers that follow the user's or distribution's choice
//! (`xdg-terminal-exec`, `x-terminal-emulator`), the terminal of the running desktop, then every
//! other terminal this module knows.

use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use tracing::{debug, warn};

/// One way to open a terminal: the program and the arguments that set its working directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TerminalLaunch {
    pub(super) program: String,
    pub(super) args: Vec<OsString>,
}

/// How a terminal is told where to start. Every launch also runs with the directory as its
/// process working directory, which is all most terminals need.
#[derive(Clone, Copy)]
enum CwdFlag {
    /// The process working directory is enough.
    None,
    /// `--flag=<dir>` as one argument.
    Joined(&'static str),
    /// `<words…> <dir>` as separate arguments.
    Separate(&'static [&'static str]),
}

/// Known terminals, most common first. Terminals that hand the window to an already running
/// instance need the explicit flag, because that instance has another working directory.
const KNOWN_TERMINALS: &[(&str, CwdFlag)] = &[
    ("gnome-terminal", CwdFlag::Joined("--working-directory")),
    ("ptyxis", CwdFlag::Separate(&["--new-window", "-d"])),
    ("kgx", CwdFlag::Joined("--working-directory")),
    ("konsole", CwdFlag::Separate(&["--workdir"])),
    ("xfce4-terminal", CwdFlag::Joined("--working-directory")),
    ("mate-terminal", CwdFlag::Joined("--working-directory")),
    ("lxterminal", CwdFlag::Joined("--working-directory")),
    ("tilix", CwdFlag::Joined("--working-directory")),
    ("terminator", CwdFlag::Joined("--working-directory")),
    ("ghostty", CwdFlag::Joined("--working-directory")),
    ("kitty", CwdFlag::Separate(&["--directory"])),
    ("alacritty", CwdFlag::Separate(&["--working-directory"])),
    ("wezterm", CwdFlag::Separate(&["start", "--cwd"])),
    ("foot", CwdFlag::Joined("--working-directory")),
    ("xterm", CwdFlag::None),
];

/// Launchers that start whatever terminal the user or the distribution configured.
const LAUNCHERS: &[&str] = &["xdg-terminal-exec", "x-terminal-emulator"];

/// The terminals a desktop ships, by a lowercase word found in `XDG_CURRENT_DESKTOP`
/// (`X-Cinnamon` contains `cinnamon`).
const DESKTOP_TERMINALS: &[(&str, &[&str])] = &[
    ("kde", &["konsole"]),
    ("gnome", &["ptyxis", "kgx", "gnome-terminal"]),
    ("xfce", &["xfce4-terminal"]),
    ("mate", &["mate-terminal"]),
    ("lxde", &["lxterminal"]),
    ("lxqt", &["qterminal"]),
    ("cinnamon", &["gnome-terminal"]),
];

/// How long a terminal gets to fail before its start counts as a success.
const START_GRACE: Duration = Duration::from_millis(300);
const START_POLL: Duration = Duration::from_millis(20);

fn launch(program: &str, flag: CwdFlag, cwd: &Path) -> TerminalLaunch {
    TerminalLaunch {
        program: program.to_owned(),
        args: launch_args(flag, cwd, &[]),
    }
}

/// The arguments that open a terminal at `cwd`, around the user's own (`$TERMINAL` may carry
/// some).
///
/// The directory flag comes first, so it is not read as part of a command the user's arguments
/// end with (`alacritty -e tmux`). A terminal with a subcommand (`wezterm start --cwd`) gets the
/// flag right after that subcommand. When the user's arguments do not name the subcommand, they
/// stay as they are: the process working directory is all such a start gets.
fn launch_args(flag: CwdFlag, cwd: &Path, user: &[&str]) -> Vec<OsString> {
    let own = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
    let words = match flag {
        CwdFlag::None => return own(user),
        CwdFlag::Joined(name) => {
            let mut arg = OsString::from(name);
            arg.push("=");
            arg.push(cwd);
            let mut args = vec![arg];
            args.extend(own(user));
            return args;
        }
        CwdFlag::Separate(words) => words,
    };
    let subcommand_len = words
        .iter()
        .take_while(|word| !word.starts_with('-'))
        .count();
    let (subcommand, options) = words.split_at(subcommand_len);
    // How many of the user's arguments come before the flag.
    let before = if subcommand.is_empty() {
        0
    } else if user.is_empty() {
        return own(words).into_iter().chain([cwd.into()]).collect();
    } else {
        match user
            .windows(subcommand_len)
            .position(|window| window == subcommand)
        {
            Some(position) => position + subcommand_len,
            None => return own(user),
        }
    };
    let (leading, trailing) = user.split_at(before);
    own(leading)
        .into_iter()
        .chain(own(options))
        .chain([cwd.into()])
        .chain(own(trailing))
        .collect()
}

fn known_flag(program: &str) -> CwdFlag {
    let name = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(program);
    KNOWN_TERMINALS
        .iter()
        .find(|(known, _)| *known == name)
        .map_or(CwdFlag::None, |(_, flag)| *flag)
}

/// Every way to open a terminal at `cwd`, best first, without duplicates.
///
/// `terminal_env` is `$TERMINAL` (a command, optionally with its own arguments) and `desktop` is
/// `$XDG_CURRENT_DESKTOP` (`KDE`, `ubuntu:GNOME`, …).
pub(super) fn terminal_candidates(
    terminal_env: Option<&str>,
    desktop: Option<&str>,
    cwd: &Path,
) -> Vec<TerminalLaunch> {
    let mut candidates: Vec<TerminalLaunch> = Vec::new();
    let mut add = |candidate: TerminalLaunch| {
        if !candidates
            .iter()
            .any(|seen| seen.program == candidate.program)
        {
            candidates.push(candidate);
        }
    };

    let mut words = terminal_env.unwrap_or_default().split_whitespace();
    if let Some(program) = words.next() {
        let user: Vec<&str> = words.collect();
        add(TerminalLaunch {
            program: program.to_owned(),
            args: launch_args(known_flag(program), cwd, &user),
        });
    }
    for launcher in LAUNCHERS {
        add(launch(launcher, CwdFlag::None, cwd));
    }
    let desktop = desktop.unwrap_or_default().to_ascii_lowercase();
    for (word, terminals) in DESKTOP_TERMINALS {
        if desktop.split(':').any(|part| part.contains(word)) {
            for terminal in *terminals {
                add(launch(terminal, known_flag(terminal), cwd));
            }
        }
    }
    for (terminal, flag) in KNOWN_TERMINALS {
        add(launch(terminal, *flag, cwd));
    }
    candidates
}

/// Starts the first terminal that exists and does not fail at once. Returns its program name.
///
/// Must run off the UI thread: it starts processes and waits [`START_GRACE`] for each.
pub(super) fn spawn_external_terminal(cwd: &Path) -> Result<String, String> {
    let terminal_env = std::env::var("TERMINAL").ok();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").ok();
    for candidate in terminal_candidates(terminal_env.as_deref(), desktop.as_deref(), cwd) {
        let mut command = Command::new(&candidate.program);
        creso_core::child_env::sanitize(&mut command);
        let spawned = command
            .args(&candidate.args)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            Ok(mut child) => {
                if started(&mut child) {
                    reap_when_closed(child, &candidate.program);
                    return Ok(candidate.program);
                }
                warn!(program = %candidate.program, "terminal ended with an error at once");
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {
                debug!(program = %candidate.program, "terminal not installed");
            }
            Err(err) => warn!(program = %candidate.program, %err, "terminal did not start"),
        }
    }
    Err(String::from(
        "No terminal emulator found. Set $TERMINAL to the command of your terminal.",
    ))
}

/// Whether `child` still runs after [`START_GRACE`], or ended without an error before. A
/// launcher that has no terminal to start (`xdg-terminal-exec` without one configured) ends with
/// an error at once, and the next candidate gets its turn. A terminal that hands the window to a
/// running instance ends without one.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn started(child: &mut Child) -> bool {
    let deadline = Instant::now() + START_GRACE;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(START_POLL),
            Ok(None) | Err(_) => return true,
        }
    }
}

/// Waits for the terminal on a thread of its own, so a closed terminal does not stay behind as a
/// zombie process for as long as the editor runs.
fn reap_when_closed(mut child: std::process::Child, program: &str) {
    let spawned = std::thread::Builder::new()
        .name(String::from("external-terminal"))
        .spawn(
            #[expect(
                clippy::disallowed_methods,
                reason = "runs on a thread that exists only to wait for the terminal"
            )]
            move || {
                let _ = child.wait();
            },
        );
    if let Err(err) = spawned {
        warn!(program, %err, "could not watch the external terminal");
    }
}

#[cfg(test)]
mod tests;
