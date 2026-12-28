//! Grok Build's background commands on a fake agent: the strip learns them from Grok's task
//! notifications, and Stop sends `_x.ai/task/kill` in the session that owns the command.

use std::path::Path;

use super::{collect_until, open_session, run_on_fake_agent};
use crate::protocol::acp::session::*;
use crate::{BackgroundTaskState, ProviderId};

#[cfg(unix)]
#[test]
fn grok_background_command_shows_and_stops() -> Result<(), Box<dyn std::error::Error>> {
    // Fake Grok: announces a background command, waits for our kill, then reports it killed.
    let script = r#"printf '%s\n' '{"jsonrpc":"2.0","method":"_x.ai/task_backgrounded","params":{"sessionId":"s1","update":{"sessionUpdate":"task_backgrounded","tool_call_id":"c1","task_id":"t1","command":"sleep 60","cwd":"/tmp","output_file":"/tmp/t1.log","description":"Wait a minute","background_reason":"requested"}}}'
IFS= read -r stop || exit 1
case "$stop" in *'"method":"_x.ai/task/kill"'*'"sessionId":"s1"'*) ;; *) exit 3 ;; esac
case "$stop" in *'"taskId":"t1"'*) ;; *) exit 4 ;; esac
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"result":{"taskId":"t1","outcome":"killed"}}}'
printf '%s\n' '{"jsonrpc":"2.0","method":"_x.ai/task_completed","params":{"sessionId":"s1","update":{"sessionUpdate":"task_completed","task_snapshot":{"task_id":"t1","command":"sleep 60","exit_code":null,"signal":"killed","completed":true,"kind":"bash","explicitly_killed":true,"is_backgrounded":true},"will_wake":true}}}'
IFS= read -r next"#;
    run_on_fake_agent(
        script,
        ProviderId::Grok,
        open_session(),
        |cmd_tx, events| {
            let started = collect_until(events, |event| {
                matches!(event, AgentEvent::BackgroundTaskUpdated { .. })
            })?;
            let Some(AgentEvent::BackgroundTaskUpdated { task, .. }) = started.last() else {
                return Err("missing background task".into());
            };
            assert_eq!(task.name, "Wait a minute");
            assert_eq!(task.state, BackgroundTaskState::Running);
            assert!(task.can_stop);
            assert_eq!(task.output_file.as_deref(), Some(Path::new("/tmp/t1.log")));

            cmd_tx.send_blocking(SessionCommand::StopBackgroundTask {
                task_id: String::from("t1"),
            })?;
            let stopped = collect_until(events, |event| {
                matches!(event, AgentEvent::BackgroundTaskUpdated { .. })
            })?;
            assert!(matches!(
                stopped.last(),
                Some(AgentEvent::BackgroundTaskUpdated { local_id: 7, task })
                    if task.id == "t1" && task.state == BackgroundTaskState::Stopped
            ));
            Ok(())
        },
    )
}
