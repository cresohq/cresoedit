use creso_agents::ProviderId;

use super::{ChatStart, NewChat, StartFacts, keeps_chat, plan_chat_start};
use crate::FailureKind;

const LIMIT: FailureKind = FailureKind::UsageLimit;

#[test]
fn only_a_usage_limit_keeps_the_chat() {
    assert!(keeps_chat(FailureKind::UsageLimit));
    assert!(!keeps_chat(FailureKind::Crashed));
    assert!(!keeps_chat(FailureKind::NotSignedIn));
    assert!(!keeps_chat(FailureKind::Unavailable));
}

#[test]
fn the_same_provider_entry_continues_its_chat_after_a_usage_limit() {
    // After waiting: only this entry ran, and its chat hit the limit.
    let facts = StartFacts {
        limited_chat: Some("chat-1"),
        interrupted: Some((ProviderId::Claude, LIMIT)),
        ..StartFacts::default()
    };
    assert_eq!(plan_chat_start(&facts), ChatStart::Continue("chat-1"));
    // Another provider took over in between and stopped too: still the entry's own chat.
    let facts = StartFacts {
        limited_chat: Some("chat-1"),
        last_failure: Some((ProviderId::Codex, LIMIT)),
        interrupted: Some((ProviderId::Codex, LIMIT)),
        retry_reason: Some("No changes were committed."),
    };
    assert_eq!(plan_chat_start(&facts), ChatStart::Continue("chat-1"));
}

#[test]
fn another_provider_takes_over_in_a_new_chat() {
    let facts = StartFacts {
        last_failure: Some((ProviderId::Claude, LIMIT)),
        interrupted: Some((ProviderId::Claude, LIMIT)),
        ..StartFacts::default()
    };
    let start = plan_chat_start(&facts);
    let expected = NewChat::Takeover {
        previous: ProviderId::Claude,
        kind: LIMIT,
    };
    assert_eq!(start, ChatStart::New(expected));
    assert!(
        expected
            .prompt("WORKFLOW")
            .starts_with("Claude Code stopped working on this issue (usage limit reached).")
    );
}

#[test]
fn a_chat_that_cannot_be_continued_gets_a_new_chat_that_names_the_interruption() {
    // The entry's chat was dropped (gone, not restorable) after a wait.
    let facts = StartFacts {
        interrupted: Some((ProviderId::Claude, LIMIT)),
        ..StartFacts::default()
    };
    let start = plan_chat_start(&facts);
    let expected = NewChat::Interrupted {
        previous: ProviderId::Claude,
        kind: LIMIT,
        retry_reason: None,
    };
    assert_eq!(start, ChatStart::New(expected));
    let prompt = expected.prompt("WORKFLOW");
    assert!(prompt.starts_with(
        "A previous run on this issue ended before it was finished: Claude Code stopped (usage limit reached)."
    ));
    assert!(prompt.contains("check `git status` and `git log` first"));
    assert!(prompt.ends_with("WORKFLOW"));
}

#[test]
fn an_interrupted_retry_keeps_the_retry_reason() {
    let facts = StartFacts {
        interrupted: Some((ProviderId::Codex, LIMIT)),
        retry_reason: Some("Checks failed."),
        ..StartFacts::default()
    };
    let start = plan_chat_start(&facts);
    assert!(matches!(start, ChatStart::New(NewChat::Interrupted { .. })));
    let ChatStart::New(new) = start else {
        return;
    };
    assert!(new.prompt("WORKFLOW").starts_with(
        "A previous run on this issue ended before it was finished: Checks failed. After the retry, Codex stopped (usage limit reached)."
    ));
}

#[test]
fn first_starts_use_the_workflow_or_the_retry_reason() {
    assert_eq!(
        plan_chat_start(&StartFacts::default()),
        ChatStart::New(NewChat::Workflow)
    );
    assert_eq!(NewChat::Workflow.prompt("WORKFLOW"), "WORKFLOW");
    let facts = StartFacts {
        retry_reason: Some("No changes were committed."),
        ..StartFacts::default()
    };
    let start = plan_chat_start(&facts);
    let expected = NewChat::Retry {
        reason: "No changes were committed.",
    };
    assert_eq!(start, ChatStart::New(expected));
    assert!(
        expected
            .prompt("WORKFLOW")
            .contains("No changes were committed.")
    );
}
