use creso_agents::BackgroundTask;

use super::*;

fn key(local_id: LocalSessionId, task_id: &str) -> FollowKey {
    FollowKey {
        local_id,
        task_id: task_id.to_owned(),
    }
}

fn task_update(local_id: LocalSessionId, task_id: &str, state: BackgroundTaskState) -> AgentEvent {
    let task = BackgroundTask {
        id: task_id.to_owned(),
        name: "dev".to_owned(),
        kind: "shell".to_owned(),
        description: "dev".to_owned(),
        can_stop: true,
        state,
        output_file: None,
    };
    AgentEvent::BackgroundTaskUpdated { local_id, task }
}

#[test]
fn ending_a_task_answers_only_its_tabs() {
    let mut follows = BackgroundFollows::default();
    let b1 = follows.add(key(1, "b1"));
    let b1_other_window = follows.add(key(1, "b1"));
    let b2 = follows.add(key(1, "b2"));

    let running = task_update(1, "b1", BackgroundTaskState::Running);
    assert_eq!(FollowEnd::from_event(&running), None);

    let event = task_update(1, "b1", BackgroundTaskState::Failed);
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
