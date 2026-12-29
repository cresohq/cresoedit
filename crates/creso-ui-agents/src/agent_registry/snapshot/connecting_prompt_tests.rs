use std::path::PathBuf;
use std::time::SystemTime;
use std::time::{Duration, UNIX_EPOCH};

use creso_agents::{AgentRunState, ChatMessageRole, ProviderId};
use creso_remote::ScheduledPromptDto;

use super::{AgentSessionState, session_to_chat_detail};

#[test]
fn remote_chat_detail_includes_scheduled_prompts() {
    let mut session = AgentSessionState::new(
        1,
        "chat".into(),
        PathBuf::from("/workspace"),
        ProviderId::Codex,
        None,
        None,
        "New chat".into(),
    );
    let send_at = UNIX_EPOCH + Duration::from_secs(60);
    let id = session
        .scheduled_prompts
        .enqueue("Wake me".into(), Vec::new(), send_at);

    let detail = session_to_chat_detail("workspace", &session, 0, None, SystemTime::now());
    assert_eq!(
        detail.scheduled_items,
        vec![ScheduledPromptDto {
            id,
            text: String::from("Wake me"),
            attachment_count: 0,
            send_at_secs: 60,
        }]
    );
    assert_eq!(detail.queue_items, []);
}

#[test]
fn remote_timeline_previews_only_the_next_prompt_until_the_connection_finishes() {
    let mut session = AgentSessionState::new(
        1,
        "chat".into(),
        PathBuf::from("/workspace"),
        ProviderId::Codex,
        None,
        None,
        "New chat".into(),
    );
    let first = session.prompt_queue.enqueue("First".into(), Vec::new());
    let second = session.prompt_queue.enqueue("Second".into(), Vec::new());

    let connecting = session_to_chat_detail("workspace", &session, 0, None, SystemTime::now());
    assert_eq!(connecting.connecting_prompt_id, Some(first));
    assert_eq!(connecting.messages.len(), 0);
    assert_eq!(connecting.queue_items.len(), 2);

    session.send_now = Some(second);
    let prioritized = session_to_chat_detail("workspace", &session, 0, None, SystemTime::now());
    assert_eq!(prioritized.connecting_prompt_id, Some(second));

    session.run_state = AgentRunState::Error;
    let failed = session_to_chat_detail("workspace", &session, 0, None, SystemTime::now());
    assert_eq!(failed.connecting_prompt_id, None);
    assert_eq!(failed.queue_items, prioritized.queue_items);

    session.send_now = None;
    session.run_state = AgentRunState::Working;
    session.prompt_queue.remove(first);
    session.push_message(ChatMessageRole::User, "First".into(), Vec::new(), false);
    let dispatched = session_to_chat_detail("workspace", &session, 0, None, SystemTime::now());
    assert_eq!(dispatched.connecting_prompt_id, None);
    assert_eq!(dispatched.messages.len(), 1);
    assert_eq!(dispatched.queue_items.len(), 1);
    assert_eq!(
        dispatched.queue_items.first().map(|item| item.id),
        Some(second)
    );
}
