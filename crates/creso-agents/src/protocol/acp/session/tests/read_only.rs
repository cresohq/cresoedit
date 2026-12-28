//! Read-only delegated sessions on a fake ACP adapter.

use super::*;
use crate::{AgentHub, SessionAccess};

#[test]
fn unsupported_read_only_session_is_rejected_before_spawn() {
    let spec = SessionLaunchSpec {
        access: SessionAccess::ReadOnly,
        provider: ProviderId::Cursor,
        ..fake_agent_spec(Path::new("."))
    };
    assert!(matches!(
        AgentHub::new().spawn_session(spec),
        Err(AgentError::Unsupported(_))
    ));
}

#[cfg(unix)]
#[test]
fn claude_must_confirm_plan_mode_before_each_prompt() -> Result<(), Box<dyn std::error::Error>> {
    let script = r#"IFS= read -r init || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
IFS= read -r new || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s"}}'
IFS= read -r mode || exit 1
case "$mode" in *'"value":"plan"'*) ;; *) exit 2 ;; esac
printf '%s\n' '{"jsonrpc":"2.0","id":3,"result":{"configOptions":[{"id":"mode","category":"mode","currentValue":"plan","options":[{"value":"plan"}]}]}}'
IFS= read -r prompt || exit 1
case "$prompt" in *'"method":"session/prompt"'*) ;; *) exit 3 ;; esac
printf '%s\n' '{"jsonrpc":"2.0","id":4,"result":{"stopReason":"end_turn"}}'
IFS= read -r mode || exit 1
case "$mode" in *'"value":"plan"'*) ;; *) exit 4 ;; esac
printf '%s\n' '{"jsonrpc":"2.0","id":5,"result":{"configOptions":[{"id":"mode","category":"mode","currentValue":"default","options":[{"value":"default"}]}]}}'
IFS= read -r rest"#;
    let dir = tempfile::tempdir()?;
    let (rpc, incoming) =
        JsonRpcProcess::spawn(Path::new("/bin/sh"), &["-c", script], dir.path(), &[])?;
    let spec = SessionLaunchSpec {
        access: SessionAccess::ReadOnly,
        approval_mode: crate::ApprovalMode::AutoApprove,
        ..fake_agent_spec(dir.path())
    };
    let (commands, inputs) = async_channel::unbounded();
    let (events, received) = async_channel::unbounded();
    thread::scope(|scope| {
        scope.spawn(|| serve_acp_session(7, &spec, &rpc, incoming, (&inputs, None), &events));
        let run = |prompt: &str| -> Result<_, Box<dyn std::error::Error>> {
            commands.send_blocking(SessionCommand::SendPrompt {
                prompt: prompt.to_owned(),
                attachments: Vec::new(),
            })?;
            collect_until(&received, |event| {
                matches!(event, AgentEvent::TurnCompleted { .. })
            })
        };
        let first = run("Review");
        let second = run("Review again");
        let _ = commands.send_blocking(SessionCommand::Close);
        rpc.shutdown();
        assert!(!first?.iter().any(|e| matches!(e, AgentEvent::Error { .. })));
        assert!(
            second?
                .iter()
                .any(|e| matches!(e, AgentEvent::Error { message, .. }
            if message.contains("did not confirm plan mode")))
        );
        Ok(())
    })
}
