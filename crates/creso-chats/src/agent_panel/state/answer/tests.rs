use std::path::PathBuf;

use creso_agents::{
    AgentEvent, ApprovalMode, ProviderId, QueuedPrompt, ToolCallInfo, ToolCallStatus,
};

use super::*;
use crate::agent_panel::events::reduce_agent_event;
use crate::context::Clock;

/// What happens in a turn.
#[derive(Debug, Clone, Copy)]
enum Step {
    Text(&'static str),
    Think,
    Tool(&'static str),
    Steer,
    Fail,
    Stop,
    End(&'static str),
}
use Step::{End, Fail, Steer, Stop, Text, Think, Tool};

fn tool(id: &str) -> ToolCallInfo {
    ToolCallInfo {
        call_id: id.into(),
        name: "Read".into(),
        summary: String::new(),
        output: None,
        status: ToolCallStatus::Running,
        touched_files: Vec::new(),
        subagent: None,
        parent_call_id: None,
        mcp: None,
    }
}

/// The replies after `steps`, each with its answer when it has one.
fn answers(steps: &[Step]) -> Vec<Option<String>> {
    let mut session = AgentSessionState::new(
        1,
        "chat".into(),
        PathBuf::from("/workspace"),
        ProviderId::Claude,
        None,
        None,
        "Chat".into(),
    );
    session.run_state = AgentRunState::Working;
    session.push_message(ChatMessageRole::User, "Go".into(), Vec::new(), false);
    for step in steps {
        let local_id = 1;
        let event = match *step {
            Text(text) => AgentEvent::TextDelta {
                local_id,
                delta: text.into(),
            },
            Think => AgentEvent::ThinkingDelta {
                local_id,
                delta: "Hm.".into(),
            },
            Tool(id) => AgentEvent::ToolCallUpdated {
                local_id,
                tool_call: tool(id),
            },
            Steer => {
                session.push_steered_message(QueuedPrompt {
                    id: 9,
                    text: "And that".into(),
                    attachments: Vec::new(),
                });
                continue;
            }
            Stop => {
                session.turn_stopped = true;
                continue;
            }
            Fail => AgentEvent::Error {
                local_id,
                message: "Lost".into(),
            },
            End(reason) => AgentEvent::TurnCompleted {
                local_id,
                stop_reason: Some(reason.into()),
            },
        };
        let clock = Clock::system();
        let _ = reduce_agent_event(Some(&mut session), event, ApprovalMode::Ask, None, clock);
    }
    let replies = session.messages.iter();
    replies
        .filter(|message| message.role == ChatMessageRole::Assistant)
        .map(|message| message.answer_start.map(|_| message.answer().to_owned()))
        .collect()
}

/// A name, what happens, and the answer of every reply.
type Case<'a> = (&'a str, &'a [Step], &'a [Option<&'a str>]);

#[test]
fn the_answer_is_what_follows_the_last_tool() {
    let cases: &[Case<'_>] = &[
        ("only text", &[Text("Do"), Text("ne.")], &[Some("Done.")]),
        (
            "notes before tools",
            &[
                Text("I look. "),
                Tool("a"),
                Text("Now I fix it."),
                Tool("b"),
                Think,
                Text("  "),
                Text("Größe "),
                Tool("b"),
                Text("ist da."),
            ],
            // The second report of a tool is no new one.
            &[Some("Größe \n\nist da.")],
        ),
        (
            "thoughts do not cut the answer",
            &[Text("First."), Think, Text("Second.")],
            &[Some("First.\n\nSecond.")],
        ),
        (
            "a tool after the answer",
            &[Tool("a"), Text("Done."), Tool("todo")],
            &[Some("Done.")],
        ),
        (
            "a message steered in",
            &[Text("I look."), Steer, Text("Both are done.")],
            &[None, Some("Both are done.")],
        ),
        ("no text", &[Tool("a")], &[None]),
        ("an error", &[Text("I look."), Fail], &[None]),
        ("a stop", &[Text("I look."), Stop], &[None]),
    ];
    for (name, steps, wanted) in cases {
        assert!(
            answers(steps).iter().all(Option::is_none),
            "{name}: the turn still runs"
        );
        let ended: Vec<Step> = steps.iter().copied().chain([End("end_turn")]).collect();
        let wanted: Vec<_> = wanted.iter().map(|text| text.map(str::to_owned)).collect();
        assert_eq!(answers(&ended), wanted, "{name}");
    }
    let cancelled = answers(&[Text("I look."), End("cancelled")]);
    assert_eq!(cancelled, [None]);
}
