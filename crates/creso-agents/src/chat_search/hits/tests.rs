use super::*;
use crate::ChatMessageRole;

fn message(id: u64, role: ChatMessageRole, text: &str) -> Arc<ChatMessage> {
    Arc::new(ChatMessage {
        id,
        role,
        text: text.to_owned(),
        thinking: String::from("needle in thinking"),
        tool_calls: Vec::new(),
        context_chips: Vec::new(),
        checkpoint: None,
        plan: None,
        is_streaming: false,
        created_at_secs: None,
        provider: None,
        answer_start: None,
    })
}

fn source(chat_id: &str, title: &str, texts: &[&str]) -> ActiveChatSource {
    ActiveChatSource {
        chat_id: chat_id.to_owned(),
        title: title.to_owned(),
        provider: ProviderId::Codex,
        updated_at_secs: 7,
        messages: (0_u64..)
            .zip(texts)
            .map(|(id, text)| message(id, ChatMessageRole::Assistant, text))
            .collect(),
    }
}

#[test]
fn lists_matching_active_chats_in_order() -> Result<(), String> {
    let query = ChatSearchQuery::parse("needle").ok_or("no query")?;
    let sources = [
        source("a", "#1", &["hay", "a needle here"]),
        source("b", "#2", &["only hay"]),
        source("c", "Needle title", &["hay"]),
    ];
    let hits: Vec<_> = search_active(&query, &sources).collect();
    let found: Vec<_> = hits
        .iter()
        .map(|hit| (hit.chat_id.as_str(), hit.found.message_index, hit.archived))
        .collect();
    assert_eq!(found, [("a", Some(1), false), ("c", None, false)]);
    Ok(())
}

#[test]
fn thinking_is_not_searched() -> Result<(), String> {
    let query = ChatSearchQuery::parse("thinking").ok_or("no query")?;
    let sources = [source("a", "#1", &["hay"])];
    assert_eq!(search_active(&query, &sources).next(), None);
    Ok(())
}

fn archive(titles: &[&str]) -> Vec<ArchivedChat> {
    let entry = |(index, title): (usize, &&str)| {
        let chat = crate::StoredChat {
            target: None,
            id: format!("chat-{index}"),
            provider: ProviderId::Codex,
            profile_id: None,
            profile_label: String::new(),
            account_label: None,
            use_api_key: None,
            remote_session_id: None,
            previous_remote_session_id: None,
            model_id: None,
            title: (*title).to_owned(),
            title_locked: false,
            marked: false,
            cwd: std::path::PathBuf::from("/tmp"),
            messages: vec![message(1, ChatMessageRole::User, "hay")],
            usage: crate::UsageSnapshot::default(),
            archived: true,
            needs_history_handoff: false,
            cancelled_wakeup_secs: None,
            setup_result: None,
            queue: crate::StoredPromptQueue::default(),
            turn_running: false,
            updated_at_secs: 0,
            opened_at_ms: 0,
            delegation: crate::ChatDelegation::Off,
            approval: None,
            imported_from: None,
        };
        ArchivedChat::new(&chat, None, std::path::PathBuf::new())
    };
    titles.iter().enumerate().map(entry).collect()
}

#[test]
fn archived_chats_are_searched_by_text_and_by_title_when_unreadable() -> Result<(), String> {
    let query = ChatSearchQuery::parse("needle").ok_or("no query")?;
    let entries = archive(&["#1", "Needle notes", "#3"]);
    let hits: Vec<_> = search_archived(&query, &entries, |entry| match entry.title.as_str() {
        "#1" => Ok(vec![SearchMessage {
            role: ChatMessageRole::User,
            text: String::from("find the needle"),
        }]),
        "#3" => Ok(Vec::new()),
        _ => Err(ChatFilesError::Missing(entry.id.clone())),
    })
    .collect();
    let mut found: Vec<_> = hits
        .iter()
        .map(|hit| (hit.title.as_str(), hit.found.message_index, hit.archived))
        .collect();
    found.sort_unstable();
    assert_eq!(found, [("#1", Some(0), true), ("Needle notes", None, true)]);
    Ok(())
}
