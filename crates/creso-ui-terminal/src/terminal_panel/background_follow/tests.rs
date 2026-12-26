use std::path::PathBuf;

use super::*;

fn task(kind: &str, name: &str, output_file: Option<&str>) -> BackgroundTask {
    BackgroundTask {
        id: String::from("b1"),
        name: name.to_owned(),
        kind: kind.to_owned(),
        description: name.to_owned(),
        can_stop: true,
        state: BackgroundTaskState::Running,
        output_file: output_file.map(PathBuf::from),
    }
}

#[test]
fn only_shell_tasks_with_an_output_file_can_be_followed() {
    let followed = FollowedTask::from_task(7, &task("shell", "npm run dev", Some("/t/b1.output")));
    assert_eq!(
        followed,
        Some(FollowedTask {
            key: FollowKey {
                local_id: 7,
                task_id: "b1".to_owned(),
            },
            name: String::from("npm run dev"),
            output_file: PathBuf::from("/t/b1.output"),
        })
    );
    assert_eq!(
        FollowedTask::from_task(7, &task("shell", "npm run dev", None)),
        None
    );
    assert_eq!(
        FollowedTask::from_task(7, &task("monitor", "watch", Some("/t/m.output"))),
        None
    );
}

#[test]
fn tab_names_fit_the_strip() {
    let long = "cargo test --workspace --all-targets -- --nocapture --test-threads 1";
    let name = tab_name(&task("shell", long, None));
    assert_eq!(name.chars().count(), MAX_TAB_NAME_CHARS);
    assert!(name.ends_with('…'));
    assert_eq!(tab_name(&task("shell", "make\nmore", None)), "make");
    assert_eq!(tab_name(&task("shell", "  ", None)), "Background command");
}

#[test]
fn labels_and_notice_show_how_the_task_ended() {
    let ending = |state| Some(FollowEnding::from(state));
    assert_eq!(follow_tab_label("dev", None), "● dev");
    assert_eq!(
        follow_tab_label("dev", ending(BackgroundTaskState::Completed)),
        "✓ dev"
    );
    assert_eq!(
        follow_tab_label("dev", ending(BackgroundTaskState::Failed)),
        "✗ dev"
    );
    assert_eq!(
        follow_tab_label("dev", ending(BackgroundTaskState::Stopped)),
        "■ dev"
    );
    assert_eq!(
        follow_tab_label("dev", Some(FollowEnding::Unknown)),
        "■ dev"
    );
    assert_eq!(
        ended_notice(FollowEnding::Failed),
        "\r\n\x1b[2m[Background task failed]\x1b[0m\r\n"
    );
    assert_eq!(
        ended_notice(FollowEnding::Unknown),
        "\r\n\x1b[2m[Background task ended]\x1b[0m\r\n"
    );
}

#[test]
fn follow_args_read_the_whole_file_and_keep_following() {
    let args = follow_args(Path::new("/tmp/tasks/b1.output"));
    assert_eq!(
        args,
        ["-n", "+1", "-F", "--", "/tmp/tasks/b1.output"].map(OsString::from)
    );
}

#[test]
fn no_output_hint_only_while_the_task_runs_without_output() {
    assert_eq!(no_output_hint(true, false), Some(NO_OUTPUT_HINT.text()));
    assert_eq!(no_output_hint(true, true), None);
    assert_eq!(no_output_hint(false, false), None);
    assert_eq!(no_output_hint(false, true), None);
}
