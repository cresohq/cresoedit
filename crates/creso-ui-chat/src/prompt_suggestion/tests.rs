use std::path::PathBuf;

use creso_agents::{
    AgentPlan, AgentRunState, ContextAttachment, PermissionRequest, PlanDecision, ProviderId,
};
use creso_chats_client::chat::ChatInfo;
use creso_chats_client::copy::{ChatCopy, ChatKey};

use super::{ComposerFill, SuggestionContext, suggestion_preview, visible_suggestion};

const READY: SuggestionContext = SuggestionContext {
    enabled: true,
    is_read_only: false,
    dictating: false,
};

fn idle_chat_with_suggestion(text: &str) -> ChatCopy {
    let mut info = ChatInfo::new(
        String::from("c1"),
        PathBuf::from("/repo"),
        ProviderId::Claude,
        String::from("Chat"),
    );
    info.run_state = AgentRunState::Idle;
    info.prompt_suggestion = Some(text.to_owned());
    ChatCopy::new(ChatKey::new(1), info)
}

#[test]
fn shows_only_when_enabled_idle_empty_and_unblocked() {
    let mut chat = idle_chat_with_suggestion("write step 2 as code");
    assert_eq!(
        visible_suggestion(&chat, READY, ComposerFill::Empty),
        Some("write step 2 as code")
    );
    // Setting off.
    assert_eq!(
        visible_suggestion(
            &chat,
            SuggestionContext {
                enabled: false,
                ..READY
            },
            ComposerFill::Empty
        ),
        None
    );
    // User typed something or attached an inline chip.
    assert_eq!(
        visible_suggestion(&chat, READY, ComposerFill::HasContent),
        None
    );
    // Read-only archive preview or active dictation.
    assert_eq!(
        visible_suggestion(
            &chat,
            SuggestionContext {
                is_read_only: true,
                ..READY
            },
            ComposerFill::Empty
        ),
        None
    );
    assert_eq!(
        visible_suggestion(
            &chat,
            SuggestionContext {
                dictating: true,
                ..READY
            },
            ComposerFill::Empty
        ),
        None
    );
    // Top-bar attachment or pending image paste hides it; removing it brings it back.
    chat.attachments
        .push(ContextAttachment::for_path(PathBuf::from("a.rs").as_path()));
    assert_eq!(visible_suggestion(&chat, READY, ComposerFill::Empty), None);
    chat.attachments.clear();
    assert_eq!(
        visible_suggestion(&chat, READY, ComposerFill::Empty),
        Some("write step 2 as code")
    );
    chat.pending_image_pastes.insert(1);
    assert_eq!(visible_suggestion(&chat, READY, ComposerFill::Empty), None);
    chat.pending_image_pastes.clear();
}

#[test]
fn hides_while_busy_permission_plan_queue_or_rewind_is_active() {
    for (case, mutate) in [
        (
            "working",
            Box::new(|c: &mut ChatCopy| c.run_state = AgentRunState::Working)
                as Box<dyn FnOnce(&mut ChatCopy)>,
        ),
        (
            "connecting",
            Box::new(|c: &mut ChatCopy| c.run_state = AgentRunState::Connecting),
        ),
        (
            "permission",
            Box::new(|c: &mut ChatCopy| {
                c.pending_permission = Some(PermissionRequest {
                    request_id: String::from("r1"),
                    title: String::from("Run command"),
                    detail: String::new(),
                    tool_name: None,
                    command: None,
                    file_path: None,
                    crosses_sandbox_boundary: false,
                    mcp_server: None,
                    options: Vec::new(),
                });
            }),
        ),
        (
            "plan",
            Box::new(|c: &mut ChatCopy| {
                c.pending_plan = Some(AgentPlan {
                    request_id: String::from("p1"),
                    tool_call_id: String::from("t1"),
                    name: None,
                    overview: None,
                    plan_markdown: String::new(),
                    todos: Vec::new(),
                    phases: Vec::new(),
                    decision: PlanDecision::Pending,
                });
            }),
        ),
        (
            "queued",
            Box::new(|c: &mut ChatCopy| {
                c.prompt_queue.enqueue(String::from("later"), Vec::new());
            }),
        ),
        ("rewinding", Box::new(|c: &mut ChatCopy| c.rewinding = true)),
    ] {
        let mut blocked = idle_chat_with_suggestion("write step 2 as code");
        mutate(&mut blocked);
        assert_eq!(
            visible_suggestion(&blocked, READY, ComposerFill::Empty),
            None,
            "{case}"
        );
    }
}

#[test]
fn shortens_long_and_multiline_suggestions_as_plain_text() {
    assert_eq!(
        suggestion_preview("write step 2\n  as\tcode\nwith tests", 96),
        "write step 2 as code with tests"
    );
    assert_eq!(suggestion_preview("hello", 5), "hello");
    assert_eq!(suggestion_preview("hello!", 5), "hell…");
    assert_eq!(suggestion_preview("a\nb\nc\nd", 5), "a b…");
    assert_eq!(
        suggestion_preview("  **bold** `/cmd`  ", 96),
        "**bold** `/cmd`"
    );
}
