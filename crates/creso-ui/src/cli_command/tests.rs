use std::path::PathBuf;

use creso_update::{FoundCli, PathHint, PathLine};

use super::*;

fn report(version: Option<Version>, by_app: bool) -> CliReport {
    CliReport {
        cli: Some(FoundCli {
            path: PathBuf::from("/opt/tools/cresocli"),
            version,
            by_app,
        }),
        path_hint: None,
    }
}

#[test]
fn a_change_ends_a_search_and_runs_alone() {
    let mut state = CliCommand::default();
    assert!(state.is_stale());
    let search = state.begin(Activity::Looking);
    let install = state.begin(Activity::Installing);
    assert_eq!((search, install), (Some(1), Some(2)));
    assert_eq!(state.begin(Activity::Installing), None);
    assert_eq!(state.begin(Activity::Removing), None);
    assert_eq!(state.begin(Activity::Looking), None);
    // The search answers late, with what was there before.
    assert!(!state.finish(1, CliReport::default(), None));
    assert_eq!(state.activity, Activity::Installing);
    assert!(state.finish(2, report(None, true), None));
    assert_eq!(state.report, Some(report(None, true)));
    assert!(!state.is_stale());
    assert_eq!(state.begin(Activity::Removing), Some(3));
}

#[test]
fn an_error_stays_until_something_changes() {
    let mut state = CliCommand::default();
    let mut answer = |activity, report, error: Option<&str>| {
        let ticket = state.begin(activity).unwrap_or_default();
        assert!(state.finish(ticket, report, error.map(str::to_owned)));
        state.error.clone()
    };
    let nothing = CliReport::default;
    answer(Activity::Looking, nothing(), None);
    let failed = answer(Activity::Installing, nothing(), Some("offline"));
    assert_eq!(failed.as_deref(), Some("offline"));
    assert_eq!(answer(Activity::Looking, nothing(), None), failed);
    assert_eq!(answer(Activity::Looking, report(None, false), None), None);
    answer(Activity::Installing, nothing(), Some("offline"));
    assert_eq!(answer(Activity::Installing, nothing(), None), None);
}

#[test]
fn the_status_names_version_and_place() {
    let version = || Some(Version::new(5, 0, 0));
    for (report, expected) in [
        (report(version(), true), "cresocli update"),
        (report(version(), false), "leaves it as it is"),
        (report(None, true), "does not start"),
        (report(None, false), "already something"),
    ] {
        let text = status(&report);
        assert!(text.contains("/opt/tools/cresocli"), "{text}");
        assert!(text.contains(expected), "{text}");
        let knows_version = report.cli.is_some_and(|cli| cli.version.is_some());
        assert_eq!(text.contains("5.0.0"), knows_version, "{text}");
    }
    let place = if cfg!(windows) {
        r"Programs\cresocli\cresocli.exe"
    } else {
        ".local/bin/cresocli"
    };
    assert!(status(&CliReport::default()).contains(place));
}

#[test]
fn the_path_hint_names_folder_file_and_line() {
    let mut report = report(None, true);
    assert_eq!(path_hint(&report), None);
    report.path_hint = Some(PathHint::Line(PathLine {
        file: "~/.zshrc",
        line: "export PATH=x",
        at_login: false,
        certain: true,
    }));
    let (text, line) = path_hint(&report).unwrap_or_default();
    assert!(text.starts_with("/opt/tools "), "{text}");
    assert!(text.contains("~/.zshrc"), "{text}");
    assert_eq!(line, Some("export PATH=x"));
    report.path_hint = Some(PathHint::UserPath);
    let (text, line) = path_hint(&report).unwrap_or_default();
    assert!(text.starts_with("/opt/tools "), "{text}");
    assert_eq!(line, None);
}

#[test]
fn says_why_a_change_failed() {
    let failed = |activity, err| match outcome(activity, &Err(err), &CliReport::default()) {
        Some(Err(text)) => text,
        other => format!("no error: {other:?}"),
    };
    let install = |err| failed(Activity::Installing, err);
    assert!(install(UpdateError::NoPackage).contains(APP_VERSION));
    assert!(install(UpdateError::NotWritable("/opt/tools".into())).contains("/opt/tools"));
    assert!(install(UpdateError::ChecksumMismatch).contains("checksum"));
    let text = failed(
        Activity::Removing,
        UpdateError::NotWritable("/opt/tools".into()),
    );
    assert!(text.starts_with("Could not remove"), "{text}");
    assert!(!text.contains("Update it"), "{text}");
    // Somebody replaced the file meanwhile: nothing was removed, and nobody says so.
    let kept = outcome(Activity::Removing, &Ok(false), &report(None, false));
    assert!(kept.is_some_and(|text| text.is_ok_and(|text| text.contains("/opt/tools"))));
    // Looking alone tells nobody anything.
    assert_eq!(
        outcome(Activity::Looking, &Ok(true), &CliReport::default()),
        None
    );
}
