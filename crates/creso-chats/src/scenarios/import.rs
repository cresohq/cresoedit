//! Exercises the registry and persistence worker with isolated external files.
use super::{AgentRegistry, Driver};
use crate::agent_registry::ChatFolders;
use crate::external_import::ExternalLocations;
use creso_agents::{AgentHub, AgentProfilesConfig, ProviderId};
use creso_chats_client::protocol::UndoImportChat;

#[test]
fn concurrent_import_restore_and_undo() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let project = root.path().canonicalize()?;
    let claude_dir = project.join("claude");
    let dir = claude_dir.join("projects/test");
    std::fs::create_dir_all(&dir)?;
    for id in ["first", "second", "third"] {
        let line = serde_json::json!({"type":"user","cwd":project,"sessionId":id,"message":{"content":id}});
        std::fs::write(dir.join(format!("{id}.jsonl")), line.to_string())?;
    }
    let mut profiles = AgentProfilesConfig::default();
    for provider in AgentProfilesConfig::default().enabled_providers() {
        profiles.set_provider_enabled(provider, provider == ProviderId::Codex);
    }
    profiles
        .custom_binaries
        .insert(ProviderId::Codex, std::env::current_exe()?);
    let driver = Driver::new(profiles);
    let (hub, agents) = AgentHub::scripted();
    driver.run(|cx| {
        AgentRegistry::init_with(hub, ChatFolders::inside(&project), &[], cx);
        AgentRegistry::attach_window(&project, 1, cx);
        cx.global_mut::<AgentRegistry>().import_locations = Some(ExternalLocations {
            claude_dir,
            codex_dir: project.join("codex"),
            antigravity_dirs: vec![],
            home_dir: None,
            temp_dirs: vec![],
        });
    });
    driver.settle();
    let (tx, rx) = async_channel::unbounded();
    for _ in 0..2 {
        let sender = tx.clone();
        driver.run(|cx| {
            AgentRegistry::import_external_chats(&project, None, cx, move |result, _| {
                assert!(sender.try_send(result).is_ok());
            });
        });
    }
    let working = || driver.run(|cx| cx.global::<AgentRegistry>().working_chats(cx.time()).len());
    assert_eq!(working(), 1);
    driver.settle();
    assert_eq!(working(), 0);
    let report = rx.try_recv()?.map_err(|e| format!("{e:?}"))?;
    assert_eq!(report.imported.len(), 3);
    assert_eq!(
        rx.try_recv()?.map_err(|e| format!("{e:?}"))?.imported.len(),
        0
    );
    let first = report.imported.first().ok_or("missing first")?;
    driver.run(|cx| {
        AgentRegistry::restore_archived_chat(&project, &first.chat_id, cx, |result, _| {
            assert!(result.is_ok(), "{result:?}");
        });
    });
    driver.settle();
    let id = agents.started().last().copied().ok_or("missing launch")?;
    let spec = agents.spec(id).ok_or("missing spec")?;
    assert_eq!(spec.provider, ProviderId::Codex);
    assert!(spec.resume_remote_id.is_none());
    agents.send(crate::scenarios::connected(id))?;
    driver.settle();
    check_undo(&driver, &project, report)
}

fn check_undo(
    driver: &Driver,
    project: &std::path::Path,
    report: creso_chats_client::protocol::ImportChatsReport,
) -> Result<(), Box<dyn std::error::Error>> {
    let retry = report.imported.last().ok_or("missing last")?.clone();
    let file = creso_agents::chat_files::ChatFiles::file_of(
        &ChatFolders::inside(project).chats,
        project,
        &retry.chat_id,
    );
    let backup = file.with_extension("backup");
    std::fs::rename(&file, &backup)?;
    std::fs::create_dir(&file)?;
    let chats = report
        .imported
        .into_iter()
        .map(|item| UndoImportChat {
            chat_id: item.chat_id,
            message_count: item.message_count,
        })
        .collect();
    let undo = |chats| -> Result<_, Box<dyn std::error::Error>> {
        let (tx, rx) = async_channel::bounded(1);
        driver.run(|cx| {
            AgentRegistry::undo_import_chats(project, chats, cx, move |result, _| {
                assert!(tx.try_send(result).is_ok());
            });
        });
        driver.settle();
        Ok(rx.try_recv()?.map_err(|e| format!("{e:?}"))?)
    };
    let partial = undo(chats)?;
    assert_eq!((partial.removed, partial.kept, partial.failed), (1, 1, 1));
    assert_eq!(
        partial.failed_chat_ids,
        std::slice::from_ref(&retry.chat_id)
    );
    std::fs::remove_dir(&file)?;
    std::fs::rename(&backup, &file)?;
    let retried = undo(vec![UndoImportChat {
        chat_id: retry.chat_id,
        message_count: retry.message_count,
    }])?;
    assert_eq!((retried.removed, retried.failed), (1, 0));
    Ok(())
}
