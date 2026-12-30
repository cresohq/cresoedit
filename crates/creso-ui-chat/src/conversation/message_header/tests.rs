use std::path::PathBuf;
use std::sync::Arc;

use creso_agents::{ChatMessage, ChatMessageRole, ToolCallInfo, ToolCallStatus};

use super::turn_edited_files;

fn message(id: u64, role: ChatMessageRole, tools: Vec<ToolCallInfo>) -> Arc<ChatMessage> {
    Arc::new(ChatMessage {
        id,
        role,
        text: String::new(),
        thinking: String::new(),
        tool_calls: tools,
        context_chips: Vec::new(),
        checkpoint: None,
        plan: None,
        is_streaming: false,
        created_at_secs: None,
        provider: None,
        answer_start: None,
    })
}

fn tool(name: &str, status: ToolCallStatus) -> ToolCallInfo {
    ToolCallInfo {
        call_id: String::from("1"),
        name: name.to_owned(),
        summary: String::new(),
        output: None,
        status,
        touched_files: vec![PathBuf::from("src/a.rs")],
        subagent: None,
        parent_call_id: None,
        mcp: None,
    }
}

#[test]
fn detects_file_edits_only_inside_the_selected_turn() {
    let messages = vec![
        message(1, ChatMessageRole::User, Vec::new()),
        message(
            2,
            ChatMessageRole::Assistant,
            vec![tool("read", ToolCallStatus::Completed)],
        ),
        message(3, ChatMessageRole::User, Vec::new()),
        message(
            4,
            ChatMessageRole::Assistant,
            vec![tool("edit", ToolCallStatus::Completed)],
        ),
        message(5, ChatMessageRole::User, Vec::new()),
        message(
            6,
            ChatMessageRole::Assistant,
            vec![tool("edit", ToolCallStatus::Failed)],
        ),
    ];
    assert!(!turn_edited_files(&messages, 1));
    assert!(turn_edited_files(&messages, 3));
    assert!(!turn_edited_files(&messages, 5));
    assert!(!turn_edited_files(&messages, 99));
}
