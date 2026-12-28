use creso_agents::{ChatMessage, ChatMessageRole, HandoffFileChange};
use creso_history::{ChatFileChange, TurnRef};

use super::handoff_file_changes;

fn message(id: u64, role: ChatMessageRole, text: &str) -> ChatMessage {
    ChatMessage {
        id,
        role,
        text: text.into(),
        thinking: String::new(),
        tool_calls: Vec::new(),
        context_chips: Vec::new(),
        checkpoint: None,
        plan: None,
        is_streaming: false,
        created_at_secs: None,
        provider: None,
    }
}

fn turn(chat: &str, prompt_id: u64) -> TurnRef {
    TurnRef {
        chat_id: chat.into(),
        prompt_id,
    }
}

fn change(path: &str, turns: Vec<TurnRef>, unknown_source: bool) -> ChatFileChange {
    ChatFileChange {
        path: path.into(),
        lines_added: 4,
        lines_removed: 2,
        lines_incomplete: false,
        turns,
        unknown_source,
    }
}

#[test]
fn names_turns_by_number_and_prompt_and_keeps_unknown_sources() {
    let long = "Refactor the parser so that it handles \"quoted\" strings and more\nsecond line";
    let messages = [
        message(10, ChatMessageRole::User, "Fix the login bug"),
        message(11, ChatMessageRole::Assistant, "Done."),
        message(
            12,
            ChatMessageRole::System,
            "Switched from Codex to Claude.",
        ),
        message(13, ChatMessageRole::User, long),
    ];
    let changes = vec![
        change("a.rs", vec![turn("c", 13), turn("c", 10)], false),
        change("gen.txt", Vec::new(), true),
        change(
            "shared.rs",
            vec![turn("c", 10), turn("x", 1), turn("y", 2)],
            false,
        ),
        change("old.rs", vec![turn("c", 99)], true),
    ];

    let files = handoff_file_changes(changes, "c", messages.iter());
    let sources: Vec<Vec<&str>> = files
        .iter()
        .map(|file| file.sources.iter().map(String::as_str).collect())
        .collect();
    assert_eq!(
        sources,
        vec![
            vec![
                "turn 1 (\"Fix the login bug\")",
                "turn 2 (\"Refactor the parser so that it handles '…\")",
            ],
            vec![],
            vec!["turn 1 (\"Fix the login bug\")", "another chat"],
            vec!["an earlier turn"],
        ]
    );
    assert_eq!(
        files.get(1),
        Some(&HandoffFileChange {
            path: "gen.txt".into(),
            lines_added: 4,
            lines_removed: 2,
            lines_incomplete: false,
            sources: Vec::new(),
            unknown_source: true,
        })
    );
    assert!(files.get(3).is_some_and(|file| file.unknown_source));
}

#[test]
fn an_empty_history_gives_an_empty_list() {
    let messages = [message(1, ChatMessageRole::User, "Hi")];
    assert_eq!(
        handoff_file_changes(Vec::new(), "c", messages.iter()),
        Vec::new()
    );
}
