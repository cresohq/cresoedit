use std::cell::Cell;
use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use creso_agents::chat_files::ChatFiles;
use creso_agents::chat_search::ActiveChatSource;
use creso_agents::{ArchivedChat, StoredChat, UsageSnapshot};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

use super::*;
use crate::server::test_support::{request, serve};
use crate::server::tests::{http_request, pair_device};
use crate::{ArchivedChatSnapshot, WorkspaceSnapshot};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

const PROJECT: &str = "/tmp/search-test";
const SEARCH: &str = "/api/v1/workspaces/ws/search";

fn stored(id: &str, title: &str, texts: &[&str]) -> TestResult<StoredChat> {
    let messages: Vec<Value> = (1..)
        .zip(texts)
        .map(|(id, text)| {
            json!({
                "id": id, "role": "Assistant", "text": text, "thinking": "a hidden needle",
                "tool_calls": [], "context_chips": [], "is_streaming": false
            })
        })
        .collect();
    Ok(serde_json::from_value(json!({
        "id": id, "provider": "codex", "profile_label": "Default", "title": title, "cwd": PROJECT,
        "messages": messages, "usage": UsageSnapshot::default(), "archived": true,
        "updated_at_secs": 5
    }))?)
}

fn archived(folder: &Path, chat: &StoredChat) -> TestResult<ArchivedChatSnapshot> {
    Ok(ArchivedChatSnapshot {
        summary: serde_json::from_value(json!({
            "chat_id": chat.id, "workspace_id": "ws", "provider": "codex", "provider_label": "Codex",
            "profile_label": "Default", "title": chat.title, "run_state": "idle",
            "has_pending_permission": false, "has_pending_plan": false, "archived": true,
            "message_count": 1, "updated_at_secs": 5
        }))?,
        transcript: ArchivedChat::new(
            chat,
            None,
            ChatFiles::file_of(folder, Path::new(PROJECT), &chat.id),
        ),
    })
}

/// Chats named by their titles; the archived ones are not on the disk.
fn chats(active: &[&str], archive: usize) -> TestResult<SearchedChats> {
    let source = |title: &&str| ActiveChatSource {
        chat_id: format!("id of {title}"),
        title: (*title).to_owned(),
        provider: ProviderId::Claude,
        updated_at_secs: 9,
        messages: Vec::new(),
    };
    let archived: TestResult<Vec<_>> = (0..archive)
        .map(|at| {
            let chat = stored(&format!("old-{at}"), "Old needle", &[])?;
            archived(Path::new("/nowhere"), &chat)
        })
        .collect();
    Ok(SearchedChats {
        active: active.iter().map(source).collect(),
        archived: Arc::new(archived?),
    })
}

#[test]
fn an_answer_is_limited_and_reads_no_further_than_needed() -> TestResult {
    let query = ChatSearchQuery::parse("needle").ok_or("no query")?;
    for (archive, hits, more, read) in [
        (MAX_HITS - 1, MAX_HITS, false, MAX_HITS - 1),
        (MAX_HITS, MAX_HITS, true, MAX_HITS),
        (MAX_HITS + 20, MAX_HITS, true, MAX_HITS),
    ] {
        let loads = Cell::new(0);
        let load = |_: &ArchivedChat| {
            loads.set(loads.get() + 1);
            Ok(Vec::new())
        };
        let found = search(&query, &chats(&["Needle", "Hay"], archive)?, load, || true);
        assert_eq!(
            (found.hits.len(), found.more, loads.get()),
            (hits, more, read),
            "{archive} archived chats"
        );
        assert!(found.hits.first().is_some_and(|hit| !hit.archived));
    }
    Ok(())
}

#[test]
fn nothing_more_is_read_once_nobody_waits() -> TestResult {
    let query = ChatSearchQuery::parse("nowhere").ok_or("no query")?;
    let loads = Cell::new(0);
    let load = |_: &ArchivedChat| {
        loads.set(loads.get() + 1);
        Ok(Vec::new())
    };
    let found = search(&query, &chats(&["Hay"], 10)?, load, || loads.get() < 3);
    assert_eq!((found, loads.get()), (SearchResponse::default(), 3));
    Ok(())
}

#[test]
fn a_snippet_is_split_at_its_matches() {
    let snippet = |text: &str, marks: &[(usize, usize)]| {
        let marks = marks.iter().map(|(start, end)| *start..*end).collect();
        let text = text.to_owned();
        let parts = snippet_parts(&Snippet { text, marks });
        let marked = |part: &SnippetPart| {
            if part.is_match {
                format!("[{}]", part.text)
            } else {
                part.text.clone()
            }
        };
        parts.iter().map(marked).collect::<Vec<_>>()
    };
    assert_eq!(
        snippet("👋 grüße an", &[(5, 12)]),
        ["👋 ", "[grüße]", " an"]
    );
    assert_eq!(snippet("ab", &[(0, 1), (1, 2)]), ["[a]", "[b]"]);
    assert_eq!(snippet("ab", &[]), ["ab"]);
}

/// The status and body of a search.
async fn ask(
    addr: std::net::SocketAddr,
    token: &str,
    path: &str,
    query: &str,
) -> TestResult<(String, Value)> {
    let body = json!({ "query": query }).to_string();
    let answer = http_request(addr, &request("POST", path, Some(token), Some(&body))).await?;
    let (head, body) = answer.split_once("\r\n\r\n").ok_or("no body")?;
    let status = head.split(' ').nth(1).ok_or("no status")?;
    Ok((status.to_owned(), serde_json::from_str(body)?))
}

#[test]
fn a_phone_finds_the_text_of_archived_chats() -> TestResult {
    serve(true, None, async |addr, bridge| {
        let folder = tempfile::tempdir()?;
        let chat = stored("old", "Hay", &["hay", "Find the NEEDLE here"])?;
        ChatFiles::open(folder.path())?.save(Path::new(PROJECT), &chat)?;
        let snapshot = WorkspaceSnapshot {
            archived_chats: Arc::new(vec![archived(folder.path(), &chat)?]),
            ..WorkspaceSnapshot::default()
        };
        bridge.sync_workspaces(BTreeMap::from([(String::from("ws"), snapshot)]));
        let (_, token) = pair_device(addr, &bridge, "").await?;

        let hit = json!({
            "chat_id": "old", "title": "Hay", "provider": "codex", "provider_label": "Codex",
            "archived": true, "updated_at_secs": 5, "message_index": 1, "matching_messages": 1,
            "snippet": [
                {"text": "Find", "match": true}, {"text": " the ", "match": false},
                {"text": "NEEDLE", "match": true}, {"text": " here", "match": false}
            ]
        });
        let nothing = json!({"hits": [], "more": false});
        for (query, expected) in [
            ("needle find", json!({"hits": [hit], "more": false})),
            ("needle missing", nothing.clone()),
            ("hidden", nothing.clone()),
            ("  ", nothing),
        ] {
            let answer = ask(addr, &token, SEARCH, query).await?;
            assert_eq!(answer, (String::from("200"), expected), "{query:?}");
        }
        let (status, _) = ask(addr, &token, "/api/v1/workspaces/gone/search", "needle").await?;
        assert_eq!(status, "404");
        Ok(())
    })
}

/// The phone closes the connection of a search when the user types on.
#[test]
fn a_search_ends_when_the_phone_hangs_up() -> TestResult {
    serve(true, None, async |addr, bridge| {
        let folder = tempfile::tempdir()?;
        // Reading all of it takes minutes.
        let chat = stored("old", "Hay", &[&"hay ".repeat(250_000)])?;
        ChatFiles::open(folder.path())?.save(Path::new(PROJECT), &chat)?;
        let archive = Arc::new(vec![archived(folder.path(), &chat)?; 50_000]);
        let snapshot = WorkspaceSnapshot {
            archived_chats: archive.clone(),
            ..WorkspaceSnapshot::default()
        };
        bridge.sync_workspaces(BTreeMap::from([(String::from("ws"), snapshot)]));
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let unused = Arc::strong_count(&archive);
        let wait_until_searching = async |searching: bool| {
            let started = Instant::now();
            while (Arc::strong_count(&archive) > unused) != searching {
                if started.elapsed() > Duration::from_secs(10) {
                    return Err(format!("still not: searching = {searching}"));
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            Ok(())
        };

        let mut phone = TcpStream::connect(addr).await?;
        let body = r#"{"query":"needle"}"#;
        let search = request("POST", SEARCH, Some(&token), Some(body));
        phone.write_all(search.as_bytes()).await?;
        wait_until_searching(true).await?;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(Arc::strong_count(&archive) > unused, "it ended by itself");
        drop(phone);
        wait_until_searching(false).await?;
        Ok(())
    })
}
