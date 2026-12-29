//! Permission requests that arrive while another one is shown.

use super::*;

#[test]
fn parallel_permission_requests_wait_in_turn_instead_of_replacing_each_other() {
    let mut session = session();
    for id in ["first", "second"] {
        let request = PermissionRequest {
            request_id: id.into(),
            title: id.into(),
            detail: String::new(),
            tool_name: None,
            command: None,
            file_path: None,
            crosses_sandbox_boundary: false,
            mcp_server: Some("other".into()),
            options: vec![perm_option("once", PermissionOptionKind::AllowOnce)],
        };
        let event = AgentEvent::PermissionRequested {
            local_id: SESSION_ID,
            request,
        };
        assert!(matches!(
            apply(&mut session, event),
            Effect::WaitForApproval
        ));
    }
    let shown = |session: &AgentSessionState| {
        session
            .pending_permission
            .as_ref()
            .map(|request| request.request_id.clone())
    };
    assert_eq!(shown(&session).as_deref(), Some("first"));
    assert!(session.settle_permission("first"));
    assert_eq!(shown(&session).as_deref(), Some("second"));
    assert_eq!(session.run_state, AgentRunState::WaitingForApproval);
}
