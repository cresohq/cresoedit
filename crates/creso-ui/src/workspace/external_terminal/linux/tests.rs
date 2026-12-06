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
                OsString::from("-1"),
                OsString::from("--directory"),
                OsString::from("/repo")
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
