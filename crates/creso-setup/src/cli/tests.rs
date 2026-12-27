use creso_setup::Manifest;

use super::{Action, Args, Command, Outcome, default_answer, parse};

fn args(line: &str) -> Result<Args, String> {
    match parse(line.split_whitespace().map(str::to_owned))? {
        Command::Run(args) => Ok(args),
        Command::Print(_) => Err("expected a run".into()),
    }
}

#[test]
fn integrations_stay_unset_unless_named() -> Result<(), String> {
    let plain = args("install --quiet")?;
    assert_eq!(
        (plain.explorer, plain.path, plain.action),
        (None, None, Action::Install)
    );
    let chosen = args("--explorer --no-path --sandbox C:\\t")?;
    assert_eq!((chosen.explorer, chosen.path), (Some(true), Some(false)));
    assert_eq!(args("uninstall")?.action, Action::Uninstall);
    assert!(args("--sandbox").is_err());
    assert!(args("--bogus").is_err());
    Ok(())
}

#[test]
fn update_mode_is_quiet_and_needs_its_own_options() -> Result<(), String> {
    let update = args("install --update --restart --result C:\\r.json")?;
    assert!(update.update.enabled && update.update.restart && update.quiet);
    assert_eq!(update.update.result, Some("C:\\r.json".into()));
    assert!(args("--restart").is_err());
    assert!(args("uninstall --update").is_err());
    assert!(args("--update --result").is_err());
    Ok(())
}

#[test]
fn launch_options_exclude_each_other_and_go_only_with_an_install() -> Result<(), String> {
    assert_eq!(args("install")?.launch, None);
    assert_eq!(args("--launch --quiet")?.launch, Some(true));
    assert_eq!(args("install --no-launch")?.launch, Some(false));
    for wrong in [
        "--launch --no-launch",
        "--no-launch --launch",
        "--update --launch",
        "--no-launch --update",
        "uninstall --launch",
        "--no-launch uninstall",
    ] {
        assert!(args(wrong).is_err(), "{wrong}");
    }
    Ok(())
}

#[test]
fn enter_means_yes_on_a_new_install_and_the_earlier_choice_on_an_upgrade() {
    assert!(default_answer(None, |old| old.explorer));
    assert!(default_answer(None, |old| old.path));
    let before = Manifest {
        explorer: false,
        path: true,
        ..Manifest::default()
    };
    assert!(!default_answer(Some(&before), |old| old.explorer));
    assert!(default_answer(Some(&before), |old| old.path));
}

#[test]
fn a_run_starts_cresoedit_and_keeps_the_console_open_only_when_needed() -> Result<(), String> {
    use Outcome::{Done, Failed, Warned};
    // Command line, how the run ended, whether CresoEdit starts, whether setup waits for Enter.
    let cases = [
        // A double-click: closes by itself, unless there is something to read.
        ("", Done, true, false),
        ("", Warned, true, true),
        ("", Failed, false, true),
        // From a terminal, which stays open anyway.
        ("install", Done, true, false),
        ("install", Warned, true, false),
        ("install", Failed, false, false),
        ("--no-launch", Done, false, false),
        ("--launch", Failed, false, false),
        ("--sandbox C:\\t", Done, false, false),
        ("--sandbox C:\\t --launch", Done, true, false),
        ("--pause", Done, true, true),
        ("--pause --no-launch", Done, false, true),
        ("--pause", Failed, false, true),
        ("--quiet", Done, false, false),
        ("--quiet", Failed, false, false),
        ("--quiet --pause", Warned, false, false),
        ("--quiet --launch", Done, true, false),
        ("--quiet --launch", Warned, true, false),
        ("--quiet --launch", Failed, false, false),
        ("uninstall", Done, false, false),
        ("uninstall --pause", Done, false, true),
        ("--update --restart", Done, false, false),
        ("--update --pause", Failed, false, false),
    ];
    for (line, outcome, starts, waits) in cases {
        let args = args(line)?;
        assert_eq!(
            (args.starts_app(outcome), args.waits_for_enter(outcome)),
            (starts, waits),
            "{line:?} {outcome:?}"
        );
    }
    Ok(())
}
