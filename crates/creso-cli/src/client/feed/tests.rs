use std::sync::Arc;

use creso_agents::{ChatMessage, ChatMessageRole, ToolCallInfo, ToolCallStatus};

use super::{Delta, Feed};

fn message(id: u64, role: ChatMessageRole, text: &str) -> ChatMessage {
    ChatMessage {
        id,
        role,
        text: text.to_owned(),
        thinking: String::new(),
        tool_calls: Vec::new(),
        context_chips: Vec::new(),
        checkpoint: None,
        plan: None,
        is_streaming: role == ChatMessageRole::Assistant,
        created_at_secs: None,
        provider: None,
        answer_start: None,
    }
}

fn tool(status: ToolCallStatus) -> ToolCallInfo {
    ToolCallInfo {
        call_id: String::from("t"),
        name: String::from("read"),
        status,
        ..ToolCallInfo::default()
    }
}

fn shown_tool(status: ToolCallStatus) -> Delta {
    Delta::Tool {
        call_id: String::from("t"),
        label: String::from("read"),
        status,
    }
}

fn follow(feed: &mut Feed, messages: &[ChatMessage]) -> Vec<Delta> {
    let messages: Vec<_> = messages.iter().cloned().map(Arc::new).collect();
    feed.follow(&messages)
}

#[test]
fn only_what_is_new_is_shown() {
    let mut feed = Feed::default();
    let user = message(1, ChatMessageRole::User, "Go");
    let mut answer = message(2, ChatMessageRole::Assistant, "Look");
    let text = |text: &str| Delta::Text(text.to_owned());
    assert_eq!(
        follow(&mut feed, &[user.clone(), answer.clone()]),
        [Delta::User(String::from("Go")), text("Look")]
    );
    answer.text.push_str("ing");
    answer.tool_calls.push(tool(ToolCallStatus::Running));
    assert_eq!(
        follow(&mut feed, &[user.clone(), answer.clone()]),
        [text("ing"), shown_tool(ToolCallStatus::Running)]
    );
    answer.tool_calls = vec![tool(ToolCallStatus::Completed)];
    assert_eq!(
        follow(&mut feed, &[user.clone(), answer.clone()]),
        [shown_tool(ToolCallStatus::Completed)]
    );
    answer.is_streaming = false;
    assert_eq!(follow(&mut feed, &[user, answer]), []);
}

#[test]
fn a_finished_answer_shows_its_tools_before_its_text() {
    let mut answer = message(1, ChatMessageRole::Assistant, "Done");
    answer.is_streaming = false;
    answer.thinking = String::from("Hm");
    answer.tool_calls.push(tool(ToolCallStatus::Completed));
    assert_eq!(
        follow(&mut Feed::default(), &[answer]),
        [
            Delta::Thinking(String::from("Hm")),
            shown_tool(ToolCallStatus::Completed),
            Delta::Text(String::from("Done")),
        ]
    );
}

#[test]
fn the_same_transcript_after_a_restart_moves_nothing() {
    let mut feed = Feed::default();
    let mut messages = [
        message(1, ChatMessageRole::User, "Go"),
        message(2, ChatMessageRole::Assistant, "Working on"),
    ];
    follow(&mut feed, &messages);
    for message in &mut messages {
        message.id += 10;
        message.is_streaming = false;
    }
    assert_eq!(follow(&mut feed, &messages), []);
    let interrupted = message(20, ChatMessageRole::System, "Interrupted");
    let [user, answer] = messages;
    assert_eq!(
        follow(&mut feed, &[user, answer, interrupted]),
        [Delta::Note(String::from("Interrupted"))]
    );
}

#[test]
fn a_transcript_that_was_taken_back_starts_over() {
    let mut feed = Feed::default();
    let first = message(1, ChatMessageRole::User, "Go");
    let old = message(2, ChatMessageRole::Assistant, "Long answer");
    follow(&mut feed, &[first.clone(), old]);
    let starts_with = |deltas: Vec<Delta>, count| {
        assert_eq!(deltas.first(), Some(&Delta::StartOver));
        assert_eq!(deltas.len(), count);
    };
    starts_with(follow(&mut feed, std::slice::from_ref(&first)), 2);
    let other = message(1, ChatMessageRole::User, "Stop");
    starts_with(follow(&mut feed, &[other]), 2);
}
