use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use creso_agents::chat_files::ChatFiles;
use creso_agents::{ArchivedChat, StoredChat, UsageSnapshot};
use serde_json::json;

use crate::server::test_support::{request, serve};
use crate::server::tests::{http_request, pair_device};
use crate::{ArchivedChatSnapshot, ChatDetailDto, RemoteCommand, WorkspaceSnapshot};

const TRANSCRIPT: &str = "One message loaded on demand";
const CHAT: &str = "/api/v1/workspaces/ws/chats/archived-1";

/// One archived chat `archived-1` with a prompt (1) and its answer (2), saved in `folder`.
pub(in crate::server) fn archive_snapshot(
    folder: &Path,
) -> Result<WorkspaceSnapshot, Box<dyn std::error::Error>> {
    let stored: StoredChat = serde_json::from_value(json!({
        "id": "archived-1",
        "provider": "codex",
        "profile_label": "Default",
        "title": "Archived chat",
        "cwd": "/tmp/archive-test",
        "messages": [{
            "id": 1, "role": "User", "text": TRANSCRIPT, "thinking": "",
            "tool_calls": [], "context_chips": [], "is_streaming": false
        }, {
            "id": 2, "role": "Assistant", "text": "An old answer", "thinking": "",
            "tool_calls": [], "context_chips": [], "is_streaming": false
        }],
        "usage": UsageSnapshot::default(),
        "archived": true,
        "updated_at_secs": 1
    }))?;
    let project = Path::new("/tmp/archive-test");
    ChatFiles::open(folder)?.save(project, &stored)?;
    let file = ChatFiles::file_of(folder, project, &stored.id);
    let transcript = ArchivedChat::new(&stored, None, file);
    Ok(WorkspaceSnapshot {
        overview: Some(serde_json::from_value(json!({
            "id": "ws", "name": "Archive test", "path": "/tmp/archive-test",
            "active_chat_count": 0, "archived_chat_count": 1, "working_count": 0,
            "approval_count": 0, "error_count": 0, "git_dirty_count": 0,
            "window_open": false, "pinned": true
        }))?),
        archived_chats: Arc::new(vec![ArchivedChatSnapshot {
            summary: serde_json::from_value(json!({
                "chat_id": "archived-1", "workspace_id": "ws",
                "provider": "codex", "provider_label": "Codex", "profile_label": "Default",
                "title": "Archived chat", "run_state": "idle", "has_pending_permission": false,
                "has_pending_plan": false, "archived": true, "message_count": 1, "updated_at_secs": 1
            }))?,
            transcript,
        }]),
        ..WorkspaceSnapshot::default()
    })
}

#[test]
fn remote_lists_archive_metadata_and_reads_a_single_detail()
-> Result<(), Box<dyn std::error::Error>> {
    serve(true, None, async |addr, bridge| {
        let folder = tempfile::tempdir()?;
        let archive = archive_snapshot(folder.path())?;
        bridge.sync_workspaces(BTreeMap::from([(String::from("ws"), archive)]));
        let unauth = http_request(addr, &request("GET", CHAT, None, None)).await?;
        assert!(unauth.starts_with("HTTP/1.1 401"));

        let (_, token) = pair_device(addr, &bridge, "").await?;
        let request = |method, path| request(method, path, Some(&token), None);
        let list = http_request(addr, &request("GET", "/api/v1/workspaces/ws/chats")).await?;
        assert!(list.starts_with("HTTP/1.1 200"));
        assert!(list.contains("\"message_count\":1"));
        assert!(!list.contains(TRANSCRIPT));

        let detail = http_request(addr, &request("GET", CHAT)).await?;
        assert!(detail.starts_with("HTTP/1.1 200"));
        let (_, body) = detail.split_once("\r\n\r\n").ok_or("missing HTTP body")?;
        let parsed: ChatDetailDto = serde_json::from_str(body)?;
        assert!(parsed.summary.archived);
        assert_eq!(
            parsed.messages.first().map(|message| message.text.as_str()),
            Some(TRANSCRIPT)
        );

        let restore = request("POST", "/api/v1/workspaces/ws/chats/archived-1/restore");
        let commands = bridge.command_receiver();
        let (response, handled) = tokio::join!(http_request(addr, &restore), async {
            let command = tokio::time::timeout(Duration::from_secs(60), commands.recv()).await??;
            let RemoteCommand::RestoreArchivedChat {
                chat_id,
                reply: Some(reply),
                ..
            } = command
            else {
                return Err("Missing archive restore command".into());
            };
            assert_eq!(chat_id, "archived-1");
            reply.respond(Err(String::from("CLI unavailable")));
            Ok::<(), Box<dyn std::error::Error>>(())
        });
        handled?;
        let response = response?;
        assert!(response.starts_with("HTTP/1.1 409"));
        assert!(response.contains("CLI unavailable"));
        Ok(())
    })
}
