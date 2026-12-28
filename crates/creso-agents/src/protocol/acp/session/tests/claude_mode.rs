//! Claude Code's permission mode follows the approval mode on a fake Claude agent.

use std::path::Path;
use std::thread;

use super::{collect_until, fake_agent_spec};
use crate::claude_mode::ClaudeModeSync;
use crate::protocol::acp::session::*;
use crate::{ApprovalMode, ConfigOption, ConfigOptionChoice};

/// The mode the last `ConfigOptionsUpdated` among `events` reports.
fn reported_mode(events: &[AgentEvent]) -> Option<String> {
    events.iter().rev().find_map(|event| match event {
        AgentEvent::ConfigOptionsUpdated { options, .. } => options
            .iter()
            .find(|opt| opt.id == "mode")
            .map(|opt| opt.current_value.clone()),
        _ => None,
    })
}

#[cfg(unix)]
#[test]
fn connect_switches_claude_from_its_own_auto_to_asking() -> Result<(), Box<dyn std::error::Error>> {
    // Claude starts in its own auto mode (from its settings) while CresoEdit says Ask.
    let script = r#"IFS= read -r init || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
IFS= read -r new || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s","configOptions":[{"id":"mode","category":"mode","currentValue":"auto","options":[{"value":"default"},{"value":"plan"},{"value":"auto"}]}]}}'
IFS= read -r set || exit 1
case "$set" in *'"configId":"mode"'*) ;; *) exit 3 ;; esac
case "$set" in *'"value":"default"'*) ;; *) exit 4 ;; esac
printf '%s\n' '{"jsonrpc":"2.0","id":3,"result":{"configOptions":[{"id":"mode","category":"mode","currentValue":"default","options":[{"value":"default"},{"value":"plan"},{"value":"auto"}]}]}}'
IFS= read -r rest"#;
    let dir = tempfile::tempdir()?;
    let (rpc, _incoming) =
        JsonRpcProcess::spawn(Path::new("/bin/sh"), &["-c", script], dir.path(), &[])?;
    let spec = fake_agent_spec(dir.path());
    let (_tx, inputs) = std::sync::mpsc::channel();
    let (events, received) = async_channel::unbounded();
    let result = initialize_acp_session(7, &spec, &rpc, (&inputs, None), &events);
    rpc.shutdown();
    assert!(result.is_ok());
    let AgentEvent::Connected { config_options, .. } = received.try_recv()? else {
        return Err("missing connection event".into());
    };
    assert!(matches!(config_options.as_slice(), [mode] if mode.current_value == "default"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_mode_claude_refuses_on_connect_is_reported_and_retried()
-> Result<(), Box<dyn std::error::Error>> {
    let script = r#"IFS= read -r init || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
IFS= read -r new || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s","configOptions":[{"id":"mode","category":"mode","currentValue":"bypassPermissions","options":[{"value":"default"},{"value":"bypassPermissions"}]}]}}'
IFS= read -r set || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":3,"error":{"code":-32603,"message":"busy"}}'
IFS= read -r rest"#;
    let dir = tempfile::tempdir()?;
    let (rpc, _incoming) =
        JsonRpcProcess::spawn(Path::new("/bin/sh"), &["-c", script], dir.path(), &[])?;
    let spec = fake_agent_spec(dir.path());
    let (_tx, inputs) = std::sync::mpsc::channel();
    let (events, received) = async_channel::unbounded();
    let result = initialize_acp_session(7, &spec, &rpc, (&inputs, None), &events);
    rpc.shutdown();
    let (mut session, _) = result.map_err(|_| "session did not open")?;
    assert!(matches!(received.try_recv()?, AgentEvent::Connected { .. }));
    assert!(matches!(
        received.try_recv()?,
        AgentEvent::Error { message, .. } if message.contains("'default'")
    ));
    // The next report or command tries again.
    let sync = session.claude_mode.as_mut().ok_or("no mode sync")?;
    assert_eq!(sync.next_request(), Some("default"));
    Ok(())
}

fn claude_mode(current: &str) -> ConfigOption {
    ConfigOption {
        id: String::from("mode"),
        category: Some(String::from("mode")),
        label: String::from("Mode"),
        current_value: current.to_owned(),
        choices: ["default", "acceptEdits", "plan", "auto"]
            .into_iter()
            .map(|value| ConfigOptionChoice {
                value: value.to_owned(),
                label: value.to_owned(),
            })
            .collect(),
    }
}

#[cfg(unix)]
#[test]
fn approval_changes_and_plan_exits_set_claudes_mode() -> Result<(), Box<dyn std::error::Error>> {
    // Fake Claude: switches to auto when asked, then plans and leaves plan with "accept edits".
    let options = |mode: &str| {
        format!(
            r#"{{"id":"mode","category":"mode","currentValue":"{mode}","options":[{{"value":"default"}},{{"value":"acceptEdits"}},{{"value":"plan"}},{{"value":"auto"}}]}}"#
        )
    };
    let update = |mode: &str| {
        format!(
            r#"printf '%s\n' '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"config_option_update","configOptions":[{}]}}}}}}'"#,
            options(mode)
        )
    };
    let reply = |id: u32, mode: &str| {
        format!(
            r#"printf '%s\n' '{{"jsonrpc":"2.0","id":{id},"result":{{"configOptions":[{}]}}}}'"#,
            options(mode)
        )
    };
    let script = [
        String::from("IFS= read -r set || exit 1"),
        String::from(r#"case "$set" in *'"value":"auto"'*) ;; *) exit 3 ;; esac"#),
        reply(1, "auto"),
        update("plan"),
        update("acceptEdits"),
        String::from("IFS= read -r back || exit 1"),
        String::from(r#"case "$back" in *'"value":"auto"'*) ;; *) exit 4 ;; esac"#),
        reply(2, "auto"),
        String::from("IFS= read -r next"),
    ]
    .join("\n");
    let dir = tempfile::tempdir()?;
    let (rpc, incoming) =
        JsonRpcProcess::spawn(Path::new("/bin/sh"), &["-c", &script], dir.path(), &[])?;
    let spec = fake_agent_spec(dir.path());
    let mut sync = ClaudeModeSync::new(ApprovalMode::Ask);
    sync.observe(&[claude_mode("default")]);
    assert_eq!(sync.next_request(), None);
    let session = AcpSession {
        remote_id: String::from("s1"),
        supports_images: false,
        supports_steering: false,
        claude_mode: Some(sync),
        first_message_context: None,
    };
    let (cmd_tx, cmd_rx) = async_channel::unbounded();
    let (event_tx, events) = async_channel::unbounded();
    let mux = multiplex_session_input("acp-test", 7, &cmd_rx, incoming)?;
    let mode_is = |wanted: &'static str| {
        move |event: &AgentEvent| {
            reported_mode(std::slice::from_ref(event)).as_deref() == Some(wanted)
        }
    };

    thread::scope(|scope| -> Result<(), Box<dyn std::error::Error>> {
        scope.spawn(move || {
            run_acp_event_loop(
                7,
                &spec,
                &session,
                &rpc,
                (LoadReplay::default(), None),
                &mux,
                &event_tx,
            );
        });
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            cmd_tx.send_blocking(SessionCommand::SetApprovalMode(ApprovalMode::Auto))?;
            collect_until(&events, mode_is("auto"))?;
            collect_until(&events, mode_is("plan"))?;
            collect_until(&events, mode_is("acceptEdits"))?;
            // Leaving plan puts Claude back into the mode the approval dropdown names.
            let back = collect_until(&events, mode_is("auto"))?;
            assert!(
                !back.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
                "{back:?}"
            );
            Ok(())
        })();
        let _ = cmd_tx.send_blocking(SessionCommand::Close);
        result
    })
}
