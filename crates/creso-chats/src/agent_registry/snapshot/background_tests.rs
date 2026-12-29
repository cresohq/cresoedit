use std::collections::hash_map::DefaultHasher;
use std::hash::Hasher;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use creso_agents::{
    BackgroundTask, BackgroundTaskState, ProviderId, ScheduledWakeup, WakeupChange,
};
use creso_remote::BackgroundWakeupDto;

use super::{AgentSessionState, hash_session_remote_state, session_to_chat_detail};

fn fingerprint(session: &AgentSessionState) -> u64 {
    let mut hasher = DefaultHasher::new();
    hash_session_remote_state(session, SystemTime::now(), &mut hasher);
    hasher.finish()
}

fn session() -> AgentSessionState {
    AgentSessionState::new(
        1,
        "chat".into(),
        PathBuf::from("/workspace"),
        ProviderId::Claude,
        None,
        None,
        "Chat".into(),
    )
}

fn task(id: &str, state: BackgroundTaskState) -> BackgroundTask {
    BackgroundTask {
        id: id.to_owned(),
        name: String::from("cargo test"),
        kind: String::from("shell"),
        description: String::from("cargo test"),
        can_stop: true,
        state,
        output_file: None,
    }
}

#[test]
fn background_work_changes_the_fingerprint_only_when_it_changes() {
    let mut session = session();
    let idle = fingerprint(&session);
    assert_eq!(fingerprint(&session), idle);

    session
        .background
        .apply_task(task("t1", BackgroundTaskState::Running));
    let running = fingerprint(&session);
    assert_ne!(running, idle);
    // Same task, same state (e.g. its output grew): nothing to push.
    assert!(
        !session
            .background
            .apply_task(task("t1", BackgroundTaskState::Running))
    );
    assert_eq!(fingerprint(&session), running);

    session
        .background
        .apply_task(task("t1", BackgroundTaskState::Paused));
    let paused = fingerprint(&session);
    assert_ne!(paused, running);

    session
        .background
        .apply_wakeup(WakeupChange::Scheduled(ScheduledWakeup {
            at: SystemTime::now() + Duration::from_secs(600),
            reason: String::from("check CI"),
        }));
    let waiting = fingerprint(&session);
    assert_ne!(waiting, paused);
    assert_eq!(fingerprint(&session), waiting);

    session
        .background
        .apply_task(task("t1", BackgroundTaskState::Completed));
    session.background.apply_wakeup(WakeupChange::Cancelled);
    assert_eq!(fingerprint(&session), idle);
}

#[test]
fn remote_chat_counts_a_working_subagent_as_background_work() {
    let mut session = session();
    let idle = fingerprint(&session);
    session
        .background
        .observe_subagent(&creso_agents::ToolCallInfo {
            call_id: String::from("launch"),
            subagent: Some(creso_agents::SubagentInfo {
                state: Some(creso_agents::SubagentState::Running),
                ..creso_agents::SubagentInfo::default()
            }),
            ..creso_agents::ToolCallInfo::default()
        });
    assert_ne!(fingerprint(&session), idle);
    let detail = session_to_chat_detail("workspace", &session, 0, None, SystemTime::now());
    assert_eq!(detail.summary.background_task_count, 1);
    assert_eq!(detail.background_tasks, []);
}

#[test]
fn remote_chat_reports_background_work_like_the_desktop() {
    let mut session = session();
    let detail = session_to_chat_detail("workspace", &session, 0, None, SystemTime::now());
    assert_eq!(detail.background_tasks, []);
    assert_eq!(detail.summary.background_task_count, 0);
    assert_eq!(detail.summary.background_wakeup, None);

    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(4_000_000_000);
    session
        .background
        .apply_task(task("t1", BackgroundTaskState::Running));
    session
        .background
        .apply_wakeup(WakeupChange::Scheduled(ScheduledWakeup {
            at,
            reason: String::from("check CI"),
        }));
    let detail = session_to_chat_detail("workspace", &session, 0, None, SystemTime::now());
    assert_eq!(detail.summary.background_task_count, 1);
    assert_eq!(
        detail.summary.background_wakeup,
        Some(BackgroundWakeupDto {
            at_secs: 4_000_000_000,
            reason: String::from("check CI"),
        })
    );
    let ids: Vec<_> = detail
        .background_tasks
        .iter()
        .map(|t| t.id.as_str())
        .collect();
    assert_eq!(ids, ["t1"]);
    assert_eq!(
        detail.background_tasks.first().map(|t| t.label.as_str()),
        Some("Shell · cargo test")
    );
}
