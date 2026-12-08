use std::path::PathBuf;

use creso_agents::BackgroundTask;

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

fn key(local_id: LocalSessionId, task_id: &str) -> FollowKey {
    FollowKey {
        local_id,
        task_id: task_id.to_owned(),
    }
}

fn ended(local_id: LocalSessionId, task_id: &str, state: BackgroundTaskState) -> AgentEvent {
    let mut task = task("shell", "npm run dev", None);
    task.id = task_id.to_owned();
    task.state = state;
    AgentEvent::BackgroundTaskUpdated { local_id, task }
}

#[test]
fn only_shell_tasks_with_an_output_file_can_be_followed() {
    let followed = FollowedTask::from_task(7, &task("shell", "npm run dev", Some("/t/b1.output")));
    assert_eq!(
        followed,
        Some(FollowedTask {
            key: key(7, "b1"),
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
fn ending_a_task_answers_only_its_tabs() {
    let mut follows = BackgroundFollows::default();
    let b1 = follows.add(key(1, "b1"));
    let b1_other_window = follows.add(key(1, "b1"));
    let b2 = follows.add(key(1, "b2"));

    let running = AgentEvent::BackgroundTaskUpdated {
        local_id: 1,
        task: task("shell", "dev", None),
    };
    assert_eq!(FollowEnd::from_event(&running), None);

    let event = ended(1, "b1", BackgroundTaskState::Failed);
    let end = FollowEnd::from_event(&event);
    assert!(end.as_ref().is_some_and(|end| follows.waits_for(end)));
    if let Some(end) = end {
        follows.end(&end);
    }
    assert_eq!(b1.try_recv(), Ok(BackgroundTaskState::Failed));
    assert_eq!(b1_other_window.try_recv(), Ok(BackgroundTaskState::Failed));
    assert!(b2.try_recv().is_err());
    assert!(!follows.waits_for(&FollowEnd::Session(2)));
}

#[test]
fn agent_exit_stops_all_its_tabs_and_closed_tabs_are_pruned() {
    let mut follows = BackgroundFollows::default();
    let b1 = follows.add(key(1, "b1"));
    let closed = follows.add(key(1, "b2"));
    let other_chat = follows.add(key(2, "b1"));
    drop(closed);
    let _b3 = follows.add(key(1, "b3"));
    assert!(!follows.waiters.contains_key(&key(1, "b2")));

    let exited = AgentEvent::Exited {
        local_id: 1,
        exit_code: Some(0),
    };
    let end = FollowEnd::from_event(&exited);
    assert_eq!(end, Some(FollowEnd::Session(1)));
    if let Some(end) = end {
        follows.end(&end);
    }
    assert_eq!(b1.try_recv(), Ok(BackgroundTaskState::Stopped));
    assert!(other_chat.try_recv().is_err());
    assert_eq!(follows.waiters.len(), 1);
}

#[test]
fn closing_an_agent_ends_its_tabs() {
    let mut follows = BackgroundFollows::default();
    let b1 = follows.add(key(3, "b1"));
    let other = follows.add(key(4, "b1"));
    follows.end_session(3);
    assert_eq!(b1.try_recv(), Ok(BackgroundTaskState::Stopped));
    assert!(other.try_recv().is_err());
    follows.end_session(3);
    assert_eq!(follows.waiters.len(), 1);
}

#[test]
fn no_output_hint_only_while_the_task_runs_without_output() {
    assert_eq!(no_output_hint(true, false), Some(NO_OUTPUT_HINT));
    assert_eq!(no_output_hint(true, true), None);
    assert_eq!(no_output_hint(false, false), None);
    assert_eq!(no_output_hint(false, true), None);
}
