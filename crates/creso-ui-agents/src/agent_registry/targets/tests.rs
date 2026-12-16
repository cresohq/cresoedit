use super::*;
use crate::agent_panel::AgentSessionState;
use creso_agents::ProviderId;

#[test]
fn target_lifetime() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let _ = creso_extensions::extract_executables_into(dir);
    let script = r#"#!/bin/sh
while IFS= read -r msg; do
  id=$(echo "$msg" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$msg" in
    *hello*) echo '{"type":"ready","api_version":1,"capabilities":["agent.targets"]}'; continue ;;
    *prepare*) value='{"location":"DIR","url":"DIR","branch":"out"}' ;;
    *status*) value='{"state":"ready","message":""}' ;;
    *teardown*) echo closed >> DIR/log; value=null ;;
    *shutdown*) exit 0 ;;
    *) continue ;;
  esac
  echo "{\"type\":\"result\",\"id\":$id,\"value\":$value}"
done
"#
    .replace("DIR", &dir.to_string_lossy());
    let offer = Offer {
        target: Contribution {
            id: "test".into(),
            name: "Test".into(),
            description: "Test".into(),
        },
        extension: "test".into(),
        program: SessionProgram::from_binary(script.into_bytes()),
        registry: Arc::default(),
        window: 1,
    };
    let cx = gpui_kit::TestAppContext::single();
    let executor = cx.update(|app| app.background_executor().clone());
    let cwd = Path::new(env!("CARGO_MANIFEST_DIR"));
    cx.update(|app| AgentRegistry::init(&[], app));
    for id in 1..=2 {
        let (target, _) = offer.clone().prepare(cwd, "chat", &executor)?;
        assert_eq!(target.location()?, dir.canonicalize()?);
        assert!(
            Target::unavailable(target.binding.clone())
                .location()
                .is_err()
        );
        let mut state = AgentSessionState::new(
            id,
            "chat".into(),
            cwd.into(),
            ProviderId::Codex,
            None,
            None,
            String::new(),
        );
        state.target = Some(target);
        cx.update(|app| {
            app.update_global::<AgentRegistry, _>(|reg, _| {
                reg.ensure_workspace_mut(cwd, true).sessions.push(state);
            });
            for phase in [Phase::Lost, Phase::Ready] {
                assert!(AgentRegistry::target_status(
                    cwd,
                    id,
                    Status {
                        state: phase,
                        message: String::new()
                    },
                    app
                ));
                let ready = app
                    .global::<AgentRegistry>()
                    .workspace(cwd)
                    .and_then(|rt| rt.session(id))
                    .and_then(|s| s.target.as_ref())
                    .is_some_and(|t| t.location().is_ok());
                assert_eq!(ready, phase == Phase::Ready);
            }
            if id == 1 {
                app.update_global::<AgentRegistry, _>(|reg, _| {
                    reg.ensure_workspace_mut(cwd, true).sessions.clear();
                });
            } else {
                assert_eq!(AgentRegistry::target_shutdown(app).len(), 1);
                AgentRegistry::shutdown_all(app);
            }
        });
        cx.run_until_parked();
    }
    assert_eq!(
        std::fs::read_to_string(dir.join("log"))?,
        "closed\nclosed\n"
    );
    Ok(())
}
