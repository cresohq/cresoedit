//! Finds and starts the user's terminal emulator on Linux.
//!
//! There is no single way to ask a Linux desktop for "the terminal", so the candidates are tried
//! in order: `$TERMINAL`, the launchers that follow the user's or distribution's choice
//! (`xdg-terminal-exec`, `x-terminal-emulator`), the terminal of the running desktop, then every
//! other terminal this module knows.

use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::Path;
use std::process::{Command, Stdio};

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

fn launch(program: &str, flag: CwdFlag, cwd: &Path) -> TerminalLaunch {
    let args = match flag {
        CwdFlag::None => Vec::new(),
        CwdFlag::Joined(name) => {
            let mut arg = OsString::from(name);
            arg.push("=");
            arg.push(cwd);
            vec![arg]
        }
        CwdFlag::Separate(words) => words
            .iter()
            .map(OsString::from)
            .chain([cwd.as_os_str().to_owned()])
            .collect(),
    };
    TerminalLaunch {
        program: program.to_owned(),
        args,
    }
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
        let mut candidate = launch(program, known_flag(program), cwd);
        // The user's own arguments come first, so a subcommand like `wezterm start` still works.
        candidate.args.splice(0..0, words.map(OsString::from));
        add(candidate);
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

/// Starts the first terminal that exists. Returns its program name.
///
/// Must run off the UI thread: it starts processes.
pub(super) fn spawn_external_terminal(cwd: &Path) -> Result<String, String> {
    let terminal_env = std::env::var("TERMINAL").ok();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").ok();
    for candidate in terminal_candidates(terminal_env.as_deref(), desktop.as_deref(), cwd) {
        let spawned = Command::new(&candidate.program)
            .args(&candidate.args)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            Ok(child) => {
                reap_when_closed(child, &candidate.program);
                return Ok(candidate.program);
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
