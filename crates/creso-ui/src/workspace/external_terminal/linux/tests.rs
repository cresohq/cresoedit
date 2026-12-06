use std::ffi::OsString;
use std::path::Path;

use super::{KNOWN_TERMINALS, TerminalLaunch, terminal_candidates};

fn programs(candidates: &[TerminalLaunch]) -> Vec<&str> {
    candidates
        .iter()
        .map(|candidate| candidate.program.as_str())
        .collect()
}

fn args_of<'a>(candidates: &'a [TerminalLaunch], program: &str) -> Option<&'a [OsString]> {
    candidates
        .iter()
        .find(|candidate| candidate.program == program)
        .map(|candidate| candidate.args.as_slice())
}

#[test]
fn the_users_terminal_comes_first_then_launchers_then_the_desktop() {
    let cwd = Path::new("/repo/my project");
    let candidates = terminal_candidates(Some("kitty"), Some("KDE"), cwd);
    assert_eq!(
        programs(&candidates).get(..4),
        Some(
            [
                "kitty",
                "xdg-terminal-exec",
                "x-terminal-emulator",
                "konsole"
            ]
            .as_slice()
        )
    );
    // Every known terminal is still tried, each once.
    let names = programs(&candidates);
    for (terminal, _) in KNOWN_TERMINALS {
        assert_eq!(names.iter().filter(|name| *name == terminal).count(), 1);
    }
}

#[test]
fn the_working_directory_is_passed_the_way_each_terminal_expects() {
    let cwd = Path::new("/repo/my project");
    let candidates = terminal_candidates(None, None, cwd);
    let os = |text: &str| OsString::from(text);
    assert_eq!(
        args_of(&candidates, "gnome-terminal"),
        Some([os("--working-directory=/repo/my project")].as_slice())
    );
    assert_eq!(
        args_of(&candidates, "konsole"),
        Some([os("--workdir"), os("/repo/my project")].as_slice())
    );
    assert_eq!(
        args_of(&candidates, "wezterm"),
        Some([os("start"), os("--cwd"), os("/repo/my project")].as_slice())
    );
    assert_eq!(args_of(&candidates, "xterm"), Some([].as_slice()));
    assert_eq!(
        args_of(&candidates, "xdg-terminal-exec"),
        Some([].as_slice())
    );
}

#[test]
fn terminal_env_may_carry_arguments_and_a_path() {
    let cwd = Path::new("/repo");
    let candidates = terminal_candidates(Some("  /usr/bin/kitty -1  "), None, cwd);
    assert_eq!(programs(&candidates).first(), Some(&"/usr/bin/kitty"));
    assert_eq!(
        args_of(&candidates, "/usr/bin/kitty"),
        Some(
            [
                OsString::from("--directory"),
                OsString::from("/repo"),
                OsString::from("-1")
            ]
            .as_slice()
        )
    );
    // An unknown terminal just starts in the directory.
    let candidates = terminal_candidates(Some("st"), None, cwd);
    assert_eq!(args_of(&candidates, "st"), Some([].as_slice()));
    // Empty or missing: the launchers lead.
    for env in [None, Some(""), Some("   ")] {
        let candidates = terminal_candidates(env, None, cwd);
        assert_eq!(programs(&candidates).first(), Some(&"xdg-terminal-exec"));
    }
}

#[test]
fn the_desktop_decides_which_terminal_is_tried_before_the_rest() {
    let cwd = Path::new("/repo");
    let after_launchers = |desktop| {
        let candidates = terminal_candidates(None, Some(desktop), cwd);
        candidates.get(2).map(|candidate| candidate.program.clone())
    };
    assert_eq!(after_launchers("KDE").as_deref(), Some("konsole"));
    assert_eq!(after_launchers("ubuntu:GNOME").as_deref(), Some("ptyxis"));
    assert_eq!(after_launchers("XFCE").as_deref(), Some("xfce4-terminal"));
    assert_eq!(
        after_launchers("X-Cinnamon").as_deref(),
        Some("gnome-terminal")
    );
    // A desktop without a terminal of its own starts with the most common one.
    assert_eq!(after_launchers("sway").as_deref(), Some("gnome-terminal"));
}

#[test]
fn the_directory_flag_fits_around_the_arguments_of_terminal_env() {
    let cwd = Path::new("/repo");
    let args = |env: &str, program: &str| {
        let candidates = terminal_candidates(Some(env), None, cwd);
        args_of(&candidates, program).map(|args| {
            args.iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join(" ")
        })
    };
    // The flag comes before a command the user's arguments end with.
    assert_eq!(
        args("alacritty -e tmux", "alacritty").as_deref(),
        Some("--working-directory /repo -e tmux")
    );
    assert_eq!(
        args("gnome-terminal -- fish", "gnome-terminal").as_deref(),
        Some("--working-directory=/repo -- fish")
    );
    // A subcommand is not repeated, and the flag follows it.
    assert_eq!(
        args("wezterm start", "wezterm").as_deref(),
        Some("start --cwd /repo")
    );
    assert_eq!(
        args("wezterm --config-file w.lua start -- tmux", "wezterm").as_deref(),
        Some("--config-file w.lua start --cwd /repo -- tmux")
    );
    // Without the subcommand the flag has no place: the process working directory is used.
    assert_eq!(
        args("wezterm connect unix", "wezterm").as_deref(),
        Some("connect unix")
    );
}

#[cfg(unix)]
#[test]
fn a_terminal_that_fails_at_once_did_not_start() -> std::io::Result<()> {
    use std::process::Command;

    use super::started;

    let mut failing = Command::new("sh").args(["-c", "exit 3"]).spawn()?;
    assert!(!started(&mut failing));
    // Handing the window to a running instance ends without an error.
    let mut handed_over = Command::new("sh").args(["-c", "exit 0"]).spawn()?;
    assert!(started(&mut handed_over));
    let mut running = Command::new("sleep").arg("30").spawn()?;
    assert!(started(&mut running));
    running.kill()?;
    running.wait()?;
    Ok(())
}
