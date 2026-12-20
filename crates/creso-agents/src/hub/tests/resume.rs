//! A stored session the CLI cannot continue is reported on `Connected`.

use std::thread;

use super::*;

fn connected_after_resume(
    provider: ProviderId,
    binary: PathBuf,
    cwd: &std::path::Path,
) -> Result<(String, Option<String>), Box<dyn std::error::Error>> {
    let mut hub = AgentHub::new();
    let rx = hub.event_receiver();
    let local_id = hub.spawn_session(SessionLaunchSpec {
        provider,
        binary,
        profile: None,
        cwd: cwd.to_path_buf(),
        resume_remote_id: Some(String::from("gone")),
        initial_model: None,
        initial_config: BTreeMap::new(),
        approval_mode: ApprovalMode::Ask,
        codex_network_access: true,
        oneshot_text: false,
        access: crate::SessionAccess::Interactive,
        extra_env: vec![(
            String::from(crate::quota::DISABLE_QUOTA_PROBE_ENV),
            String::from("1"),
        )],
        restore_cwd: None,
        mcp_servers: Vec::new(),
        system_instructions: None,
    })?;
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        match rx.try_recv() {
            Ok(AgentEvent::Connected {
                remote_session_id,
                resume_failed,
                ..
            }) => {
                hub.close_session(local_id);
                return Ok((remote_session_id, resume_failed));
            }
            Ok(AgentEvent::Error { message, .. }) => return Err(message.into()),
            Ok(_) => {}
            Err(_) => thread::sleep(Duration::from_millis(15)),
        }
    }
    Err(format!("{provider} did not connect").into())
}

#[test]
fn failed_acp_session_load_starts_fresh_and_reports_the_old_session()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let binary = write_mock_acp(temp.path())?;
    let (remote, failed) = connected_after_resume(ProviderId::Antigravity, binary, temp.path())?;
    assert_eq!(remote, "acp-1");
    assert_eq!(failed.as_deref(), Some("gone"));
    Ok(())
}

#[test]
fn failed_codex_thread_resume_starts_fresh_and_reports_the_old_thread()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let binary = write_mock_codex(temp.path())?;
    let (remote, failed) = connected_after_resume(ProviderId::Codex, binary, temp.path())?;
    assert_eq!(remote, "thr-1");
    assert_eq!(failed.as_deref(), Some("gone"));
    Ok(())
}
