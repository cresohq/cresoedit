use std::collections::BTreeMap;
use std::error::Error;
use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::server::test_support::{request, serve};
use crate::server::tests::{http_request, pair_device};
use crate::test_support::empty_chat;
use crate::{
    FileMatchDto, FindFilesError, MentionError, PromptCommandsDto, RemoteBridge, RemoteCommand,
    SchedulePromptError, SendPromptError, WorkspaceSnapshot,
};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

const CHAT: &str = "/api/v1/workspaces/ws-1/chats/chat-1";

/// Shows the chat `chat-1` of a project in `root`.
fn show_project(bridge: &RemoteBridge, root: &Path) {
    let snapshot = WorkspaceSnapshot {
        root_path: root.to_path_buf(),
        active_chats: vec![empty_chat()],
        ..WorkspaceSnapshot::default()
    };
    bridge.sync_workspaces(BTreeMap::from([(String::from("ws-1"), snapshot)]));
}

/// Sends a request and lets `host` answer the command it causes.
#[expect(clippy::future_not_send, reason = "runs on the thread of its test")]
async fn ask(
    (addr, bridge): (SocketAddr, &RemoteBridge),
    request: &str,
    host: impl FnOnce(RemoteCommand) -> TestResult,
) -> TestResult<String> {
    let commands = bridge.command_receiver();
    let host =
        async { host(tokio::time::timeout(Duration::from_secs(60), commands.recv()).await??) };
    let (response, handled) = tokio::join!(http_request(addr, request), host);
    handled?;
    response
}

#[test]
fn the_host_says_what_a_message_can_use() -> TestResult {
    serve(false, None, async |addr, bridge| {
        let path = format!("{CHAT}/commands");
        let refused = http_request(addr, &request("GET", &path, None, None)).await?;
        assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let list = request("GET", &path, Some(&token), None);
        for answers in [true, false] {
            let response = ask((addr, &bridge), &list, |command| {
                let RemoteCommand::ListPromptCommands { reply, .. } = command else {
                    return Err(format!("{command:?}").into());
                };
                if answers {
                    reply.respond(PromptCommandsDto::default());
                }
                Ok(())
            });
            let status = if answers { "200" } else { "404" };
            let response = response.await?;
            assert!(
                response.starts_with(&format!("HTTP/1.1 {status}")),
                "{response}"
            );
        }
        Ok(())
    })
}

#[test]
fn files_are_found_by_the_host_while_the_setting_is_on() -> TestResult {
    serve(false, None, async |addr, bridge| {
        let find = |query: &str| format!("/api/v1/workspaces/ws-1/files?q={query}");
        let refused = http_request(addr, &request("GET", &find("a"), None, None)).await?;
        assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let get = |query: &str| request("GET", &find(query), Some(&token), None);
        let found = FileMatchDto {
            path: "src/my file.rs".into(),
            folder: false,
        };
        for (answer, status, says) in [
            (Ok(vec![found]), "200", "src/my file.rs"),
            (Err(FindFilesError::NotOpen), "409", "Open this project"),
            (Err(FindFilesError::Loading), "409", "still listing"),
            (Err(FindFilesError::Off), "403", "turned off"),
        ] {
            let search = get("my%20f");
            let response = ask((addr, &bridge), &search, |command| match command {
                RemoteCommand::FindFiles { query, reply, .. } if query == "my f" => {
                    reply.respond(answer);
                    Ok(())
                }
                other => Err(format!("{other:?}").into()),
            });
            let response = response.await?;
            assert!(
                response.starts_with(&format!("HTTP/1.1 {status}")),
                "{response}"
            );
            assert!(response.contains(says), "{response}");
        }
        let endless = http_request(addr, &get(&"a".repeat(300))).await?;
        assert!(endless.contains(r#"{"files":[]}"#), "{endless}");

        bridge.set_file_mentions_enabled(false);
        let off = http_request(addr, &get("a")).await?;
        assert!(off.starts_with("HTTP/1.1 403"), "{off}");
        let me = http_request(addr, &request("GET", "/api/v1/me", Some(&token), None)).await?;
        assert!(me.contains(r#""file_mentions":false"#), "{me}");
        assert!(bridge.command_receiver().is_empty());
        Ok(())
    })
}

/// A project with a folder, a file, and, where the system has links, one that leaves it.
fn project() -> TestResult<tempfile::TempDir> {
    let folder = tempfile::tempdir()?;
    std::fs::create_dir_all(folder.path().join("app/src"))?;
    std::fs::write(folder.path().join("app/src/main.rs"), "")?;
    std::fs::write(folder.path().join("key"), "")?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(folder.path(), folder.path().join("app/out"))?;
    Ok(folder)
}

fn picked(path: &str) -> Value {
    json!([{ "path": path, "text": "@it" }])
}

#[test]
fn only_files_of_the_project_reach_the_host() -> TestResult {
    let folder = project()?;
    serve(false, None, async |addr, bridge| {
        show_project(&bridge, &folder.path().join("app"));
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let later = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
        let requests = |files: &Value| {
            let prompt = json!({ "prompt": "See @it", "files": files }).to_string();
            let send_at = later.as_secs() + 600;
            let plan = json!({ "text": "See @it", "send_at_secs": send_at, "files": files });
            [("prompt", prompt), ("scheduled", plan.to_string())].map(|(route, body)| {
                request(
                    "POST",
                    &format!("{CHAT}/{route}"),
                    Some(&token),
                    Some(&body),
                )
            })
        };
        let absolute = folder.path().join("app/src/main.rs");
        let absolute = absolute.to_string_lossy();
        for path in [
            "",
            "../key",
            "src/../../key",
            "out/key",
            "gone.rs",
            &absolute,
        ] {
            for request in requests(&picked(path)) {
                let response = http_request(addr, &request).await?;
                assert!(response.starts_with("HTTP/1.1 400"), "{path}: {response}");
                assert!(
                    response.contains("not in this project"),
                    "{path}: {response}"
                );
            }
        }
        let many = vec![json!({ "path": "src", "text": "@src" }); 21];
        bridge.set_file_mentions_enabled(false);
        for (files, says) in [(picked("src"), "turned off"), (json!(many), "at most 20")] {
            for request in requests(&files) {
                let response = http_request(addr, &request).await?;
                assert!(response.starts_with("HTTP/1.1 400"), "{response}");
                assert!(response.contains(says), "{response}");
            }
        }
        assert!(bridge.command_receiver().is_empty());

        bridge.set_file_mentions_enabled(true);
        for path in ["src", "src/main.rs"] {
            for request in requests(&picked(path)) {
                // The phone hears what the host makes of it.
                let gone = MentionError::Skill("review".into());
                let response = ask((addr, &bridge), &request, |command| {
                    let mentions = match command {
                        RemoteCommand::SendPrompt {
                            mentions,
                            reply: Some(reply),
                            ..
                        } => {
                            reply.respond(Err(SendPromptError::Mention(gone)));
                            mentions
                        }
                        RemoteCommand::SchedulePrompt { request, reply, .. } => {
                            reply.respond(Err(SchedulePromptError::Mention(gone)));
                            request.mentions
                        }
                        other => return Err(format!("{other:?}").into()),
                    };
                    let paths = mentions.files.iter().map(|file| &*file.path);
                    assert_eq!(paths.collect::<Vec<_>>(), [path]);
                    Ok(())
                });
                let response = response.await?;
                assert!(response.contains("‘review’ does not exist"), "{response}");
            }
        }
        Ok(())
    })
}
