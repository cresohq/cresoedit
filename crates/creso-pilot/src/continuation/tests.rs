use creso_agents::ProviderId;

use super::{ChatStart, ContinueChat, NewChat, StartFacts, plan_chat_start};
use crate::{FailureKind, FinishMode, PromptContext};

const LIMIT: FailureKind = FailureKind::UsageLimit;
const CRASH: FailureKind = FailureKind::Crashed;

fn ctx() -> PromptContext<'static> {
    PromptContext {
        issue_number: 42,
        issue_title: "Switch in same chat",
        issue_url: "https://github.com/o/r/issues/42",
        repo: "o/r",
        base_branch: "main",
        branch: "pilot/42-switch",
        worktree: "/tmp/wt",
        finish: FinishMode::OpenPr,
    }
}

#[test]
fn the_same_provider_entry_resumes_its_chat_after_a_usage_limit() {
    let facts = StartFacts {
        existing_chat: Some("chat-1"),
        same_entry: true,
        interrupted: Some((ProviderId::Claude, LIMIT)),
        ..StartFacts::default()
    };
    assert_eq!(
        plan_chat_start(&facts),
        ChatStart::Continue {
            chat_id: "chat-1",
            prompt: ContinueChat::UsageLimit,
        }
    );
    let prompt = ContinueChat::UsageLimit.prompt(&ctx(), "");
    assert!(
        prompt.starts_with(
            "Your run on issue #42 was interrupted because the usage limit was reached."
        )
    );
}

#[test]
fn another_provider_or_non_limit_failure_takes_over_in_the_existing_chat() {
    for (same_entry, previous, kind) in [
        (false, ProviderId::Claude, LIMIT),
        (false, ProviderId::Claude, CRASH),
        (false, ProviderId::Claude, FailureKind::NotSignedIn),
        (false, ProviderId::Codex, LIMIT),
        (true, ProviderId::Claude, CRASH),
    ] {
        let facts = StartFacts {
            existing_chat: Some("chat-1"),
            same_entry,
            last_failure: Some((previous, kind)),
            interrupted: Some((previous, kind)),
            ..StartFacts::default()
        };
        let expected = ContinueChat::Takeover { previous, kind };
        assert_eq!(
            plan_chat_start(&facts),
            ChatStart::Continue {
                chat_id: "chat-1",
                prompt: expected,
            },
            "same_entry={same_entry} {previous} {kind:?}"
        );
        let prompt = expected.prompt(&ctx(), "");
        assert!(prompt.starts_with(&format!(
            "{} stopped working on issue #42 ({}).",
            previous.display_name(),
            kind.label()
        )));
        assert!(prompt.contains("check `git status` and `git log` first"));
        assert!(prompt.contains("PILOT-RESULT: done | blocked | failed"));
    }
}

#[test]
fn conflict_resolution_always_sends_the_conflict_prompt_into_the_existing_chat() {
    for same_entry in [true, false] {
        let facts = StartFacts {
            existing_chat: Some("chat-1"),
            same_entry,
            last_failure: Some((ProviderId::Claude, LIMIT)),
            interrupted: Some((ProviderId::Claude, LIMIT)),
            conflict: true,
            ..StartFacts::default()
        };
        assert_eq!(
            plan_chat_start(&facts),
            ChatStart::Continue {
                chat_id: "chat-1",
                prompt: ContinueChat::Conflict,
            },
            "same_entry={same_entry}"
        );
    }
    let prompt = ContinueChat::Conflict.prompt(&ctx(), "");
    assert!(prompt.contains("rebase onto `origin/main`"));
}

#[test]
fn a_retried_or_stopped_run_continues_its_chat_even_if_an_unavailable_provider_was_skipped() {
    let facts = StartFacts {
        existing_chat: Some("old-chat"),
        last_failure: Some((ProviderId::Codex, FailureKind::Unavailable)),
        retry_reason: Some("Checks failed."),
        ..StartFacts::default()
    };
    let expected = ContinueChat::Retry {
        reason: "Checks failed.",
    };
    assert_eq!(
        plan_chat_start(&facts),
        ChatStart::Continue {
            chat_id: "old-chat",
            prompt: expected,
        }
    );
    assert!(expected.prompt(&ctx(), "").contains("Checks failed."));
}

#[test]
fn empty_existing_chat_sends_full_workflow_takeover_in_place() {
    let facts = StartFacts {
        existing_chat: Some("empty-chat"),
        chat_is_empty: true,
        same_entry: false,
        last_failure: Some((ProviderId::Claude, FailureKind::NotSignedIn)),
        interrupted: Some((ProviderId::Claude, FailureKind::NotSignedIn)),
        retry_reason: None,
        conflict: false,
    };
    let expected = ContinueChat::Fresh(NewChat::Takeover {
        previous: ProviderId::Claude,
        kind: FailureKind::NotSignedIn,
    });
    assert_eq!(
        plan_chat_start(&facts),
        ChatStart::Continue {
            chat_id: "empty-chat",
            prompt: expected,
        }
    );
    let prompt = expected.prompt(&ctx(), "FULL WORKFLOW");
    assert!(
        prompt.starts_with("Claude Code stopped working on this issue (not signed in)."),
        "{prompt}"
    );
    assert!(prompt.ends_with("FULL WORKFLOW"), "{prompt}");
}

#[test]
fn a_chat_that_cannot_be_continued_falls_back_to_a_new_chat_with_takeover_or_interruption() {
    // Another provider stopped in this round, and the chat was deleted/unusable.
    let takeover = StartFacts {
        last_failure: Some((ProviderId::Claude, LIMIT)),
        interrupted: Some((ProviderId::Claude, LIMIT)),
        ..StartFacts::default()
    };
    let expected = NewChat::Takeover {
        previous: ProviderId::Claude,
        kind: LIMIT,
    };
    assert_eq!(plan_chat_start(&takeover), ChatStart::New(expected));
    assert!(
        expected
            .prompt("WORKFLOW")
            .starts_with("Claude Code stopped working on this issue (usage limit reached).")
    );

    // After a wait (last_failure cleared), the chat could not be continued.
    let interrupted = StartFacts {
        interrupted: Some((ProviderId::Claude, LIMIT)),
        ..StartFacts::default()
    };
    let expected = NewChat::Interrupted {
        previous: ProviderId::Claude,
        kind: LIMIT,
        retry_reason: None,
    };
    assert_eq!(plan_chat_start(&interrupted), ChatStart::New(expected));
    let prompt = expected.prompt("WORKFLOW");
    assert!(prompt.starts_with(
        "A previous run on this issue ended before it was finished: Claude Code stopped (usage limit reached)."
    ));
    assert!(prompt.contains("check `git status` and `git log` first"));
    assert!(prompt.ends_with("WORKFLOW"));
}

#[test]
fn an_interrupted_retry_keeps_the_retry_reason_in_a_new_chat() {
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
    let expected = NewChat::Retry {
        reason: "No changes were committed.",
    };
    assert_eq!(plan_chat_start(&facts), ChatStart::New(expected));
    assert!(
        expected
            .prompt("WORKFLOW")
            .contains("No changes were committed.")
    );
}
