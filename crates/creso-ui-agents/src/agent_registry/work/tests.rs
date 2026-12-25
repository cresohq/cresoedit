use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use creso_agents::{
    AgentRunState, BackgroundTask, BackgroundTaskState, ProviderId, ScheduledWakeup, WAKEUP_GRACE,
    WakeupChange,
};

use super::{AgentWork, WorkspaceAgentRuntime};
use crate::agent_panel::AgentSessionState;

fn chat(local_id: u64, cwd: &Path) -> AgentSessionState {
    let mut session = AgentSessionState::new(
        local_id,
        format!("codex-{local_id}"),
        cwd.to_path_buf(),
        ProviderId::Codex,
        None,
        None,
        String::from("#1"),
    );
    session.run_state = AgentRunState::Idle;
    session
}

fn runtime() -> WorkspaceAgentRuntime {
    let cwd = PathBuf::from("/nonexistent/creso-work");
    let mut runtime = WorkspaceAgentRuntime::new(&cwd, false);
    runtime.sessions = vec![chat(1, &cwd), chat(2, &cwd)];
    // An open window or an open chat is no work.
    runtime.attached_windows.insert(1);
    runtime
}

#[test]
fn a_turn_and_an_open_approval_are_work_but_an_open_chat_is_not()
-> Result<(), Box<dyn std::error::Error>> {
    let mut runtime = runtime();
    let now = SystemTime::now();
    assert_eq!(runtime.work(now), AgentWork::None);
    for (state, expected) in [
        (AgentRunState::Working, AgentWork::Running),
        (AgentRunState::WaitingForApproval, AgentWork::Running),
        (AgentRunState::Error, AgentWork::None),
        (AgentRunState::Idle, AgentWork::None),
    ] {
        runtime.sessions.last_mut().ok_or("no chat")?.run_state = state;
        assert_eq!(runtime.work(now), expected, "{state:?}");
    }
    Ok(())
}

#[test]
fn background_tasks_outlast_a_wakeup_which_ends_on_its_own()
-> Result<(), Box<dyn std::error::Error>> {
    let mut runtime = runtime();
    let now = SystemTime::now();
    let at = now + Duration::from_secs(300);
    let end = at + WAKEUP_GRACE;
    let session = runtime.sessions.first_mut().ok_or("no chat")?;
    session
        .background
        .apply_wakeup(WakeupChange::Scheduled(ScheduledWakeup {
            at,
            reason: String::from("check CI"),
        }));
    assert_eq!(runtime.work(now), AgentWork::Until(end));
    assert_eq!(runtime.work(end), AgentWork::None);

    let session = runtime.sessions.last_mut().ok_or("no chat")?;
    session.background.apply_task(BackgroundTask {
        id: String::from("t1"),
        name: String::from("sleep 60"),
        kind: String::from("shell"),
        description: String::new(),
        can_stop: true,
        state: BackgroundTaskState::Running,
        output_file: None,
    });
    assert_eq!(runtime.work(now), AgentWork::Running);
    Ok(())
}
