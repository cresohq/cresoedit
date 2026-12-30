//! Any changes of a transcript, in any steps, reach a client.

use std::sync::Arc;

use creso_agents::{ChatMessage, ChatMessageRole, ProviderId, ToolCallInfo, ToolCallStatus};
use creso_chats_client::copy::ChatsCopy;
use creso_chats_client::protocol::{Batch, Change, ChatChange};
use proptest::prelude::*;

use super::client::{TestResult, sent};
use crate::agent_panel::state::MessageLog;
use crate::clients::shadow::Transcript;
use creso_chats_client::chat::ChatInfo;

#[derive(Debug, Clone)]
enum Step {
    Text(String),
    Thinking(String),
    Tool(usize, bool),
    /// A new message; it is written over time or finished at once.
    Push(bool),
    Finish,
    /// Changes an old message.
    Touch(usize),
    Truncate(usize),
    /// Everything so far goes to the client.
    Send,
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let step = prop_oneof![
        4 => "[a-zß€ ]{0,6}".prop_map(Step::Text),
        2 => "[a-zß€ ]{0,6}".prop_map(Step::Thinking),
        2 => (0..3_usize, any::<bool>()).prop_map(|(place, done)| Step::Tool(place, done)),
        2 => any::<bool>().prop_map(Step::Push),
        2 => Just(Step::Finish),
        1 => (0..6_usize).prop_map(Step::Touch),
        1 => (0..6_usize).prop_map(Step::Truncate),
        5 => Just(Step::Send),
    ];
    prop::collection::vec(step, 1..40)
}

fn message(id: u64, is_streaming: bool) -> Arc<ChatMessage> {
    Arc::new(ChatMessage {
        id,
        role: ChatMessageRole::Assistant,
        text: String::new(),
        thinking: String::new(),
        tool_calls: Vec::new(),
        context_chips: Vec::new(),
        checkpoint: None,
        plan: None,
        is_streaming,
        created_at_secs: Some(id),
        provider: Some(ProviderId::Claude),
        answer_start: None,
    })
}

fn change(log: &mut MessageLog, step: Step, next_id: &mut u64) {
    match step {
        Step::Text(text) => log.append_text(&text),
        Step::Thinking(text) => log.append_thinking(&text),
        Step::Tool(place, done) => {
            if let Some(last) = log.last_mut() {
                let calls = &mut Arc::make_mut(last).tool_calls;
                let call = ToolCallInfo {
                    call_id: place.to_string(),
                    name: "read".into(),
                    summary: String::new(),
                    output: None,
                    status: if done {
                        ToolCallStatus::Completed
                    } else {
                        ToolCallStatus::Running
                    },
                    touched_files: Vec::new(),
                    subagent: None,
                    parent_call_id: None,
                    mcp: None,
                };
                match calls.get_mut(place) {
                    Some(known) => *known = call,
                    None => calls.push(call),
                }
            }
        }
        Step::Push(is_streaming) => {
            *next_id += 1;
            log.push(message(*next_id, is_streaming));
        }
        Step::Finish => {
            if let Some(last) = log.last_mut() {
                Arc::make_mut(last).is_streaming = false;
            }
        }
        Step::Touch(place) => {
            if let Some(old) = log.get_mut(place) {
                Arc::make_mut(old).text.insert(0, '!');
            }
        }
        Step::Truncate(count) => log.truncate(count),
        Step::Send => {}
    }
}

/// A client that has one chat and reads it.
struct Reader {
    copy: ChatsCopy,
    number: u64,
}

impl Reader {
    fn hear(&mut self, changes: Vec<ChatChange>, through_json: bool) -> TestResult {
        self.number += 1;
        let changes = changes.into_iter().map(|change| Change::Chat {
            project: "/p".into(),
            chat_id: "chat".into(),
            change,
        });
        let batch = Batch {
            number: self.number,
            first: self.number == 1,
            changes: changes.collect(),
            replies: Vec::new(),
        };
        let batch = if through_json { sent(&batch)? } else { batch };
        self.copy.apply(batch);
        Ok(())
    }

    fn messages(&self) -> &[Arc<ChatMessage>] {
        let project = self.copy.project("/p".as_ref());
        let chat = project.and_then(|project| project.chats.first());
        chat.map_or(&[], |chat| &chat.messages)
    }
}

proptest! {
    #[test]
    fn a_client_has_the_transcript_after_any_changes(steps in steps(), through_json in any::<bool>()) {
        let mut log = MessageLog::from(vec![message(1, true)]);
        let mut next_id = 1;
        let (mut known, first) = Transcript::new(&log);
        let mut reader = Reader { copy: ChatsCopy::default(), number: 0 };
        let info = ChatInfo::new("chat".into(), "/p".into(), ProviderId::Claude, "#1".into());
        reader.hear(
            vec![ChatChange::New(Box::new(info)), ChatChange::Transcript(first)],
            through_json,
        ).map_err(|error| TestCaseError::fail(error.to_string()))?;
        for step in steps.into_iter().chain([Step::Send]) {
            let send = matches!(step, Step::Send);
            change(&mut log, step, &mut next_id);
            if send {
                let mut changes = Vec::new();
                known.catch_up(&log, &mut |change| changes.push(change));
                reader.hear(changes, through_json).map_err(|error| TestCaseError::fail(error.to_string()))?;
                prop_assert_eq!(reader.messages(), &**log);
                // A view may hold the message meanwhile; writing must not reach it.
                if let Some(last) = log.last().filter(|last| last.is_streaming) {
                    prop_assert_eq!(Arc::strong_count(last), 1, "each word would copy the message");
                }
            }
        }
    }
}
