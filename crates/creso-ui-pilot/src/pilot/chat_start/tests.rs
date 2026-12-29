//! Continuing the chat of an earlier run and switching providers in place.

use std::path::Path;

use creso_agents::ProviderId;
use creso_github::{IssueState, IssueSummary};
use creso_kit::{Entity, TestAppContext};
use creso_pilot::{FailureKind, FleetEvent, PilotProvider, ResumePoint};

use super::Resume;
use crate::automation::fake::{
    ARCHIVED, ARCHIVED_BROKEN, EMPTY, FakeHost, GONE, QUEUES, STILL_WORKS, take_recorded,
};
use crate::automation::{self, Env};
use crate::pilot::PilotHub;
use crate::pilot::project::{CurrentRun, PilotProject};

const ISSUE: u64 = 7;

fn provider(provider: ProviderId, profile_id: Option<&str>, model: Option<&str>) -> PilotProvider {
    PilotProvider {
        provider,
        profile_id: profile_id.map(ToOwned::to_owned),
        model: model.map(ToOwned::to_owned),
        thinking: None,
        priority: 0,
    }
}

fn setup_run(
    name: &str,
    providers: Vec<PilotProvider>,
    init: impl FnOnce(&mut CurrentRun),
    cx: &TestAppContext,
) -> Entity<PilotProject> {
    let project = format!("/tmp/creso-pilot-chat-start-test/{name}");
    let pilot = cx.update(|cx| {
        automation::install(&FakeHost, cx);
        PilotHub::project(Path::new(&project), cx)
    });
    cx.update(|cx| {
        pilot.update(cx, |pilot, _| {
            for event in [
                FleetEvent::Play,
                FleetEvent::QueueLoaded(vec![ISSUE]),
                FleetEvent::Prepared(ISSUE),
            ] {
                pilot.fleet.apply(event);
            }
            let issue = IssueSummary {
                number: ISSUE,
                title: String::from("Issue"),
                body: String::new(),
                labels: Vec::new(),
                created_at: String::new(),
                url: String::new(),
                state: IssueState::Open,
            };
            let mut run = CurrentRun::new(issue, 1, providers);
            run.base = String::from("main");
            run.branch = String::from("pilot/7-issue");
            init(&mut run);
            pilot.runs.insert(ISSUE, run);
        });
    });
    pilot
}

/// The chat the run of the issue works in after it tried to continue `chat_id`.
fn continued(chat_id: &str, cx: &TestAppContext) -> Option<String> {
    let _ = take_recorded(chat_id);
    let entry = provider(ProviderId::Claude, None, None);
    let pilot = setup_run(chat_id, vec![entry.clone()], |_| {}, cx);
    cx.update(|cx| {
        pilot.update(cx, |pilot, cx| {
            let resume = Resume {
                issue: ISSUE,
                index: 0,
                chat_id: chat_id.to_owned(),
                entry,
                initial_config: None,
                prompt: String::from("Go on"),
                env: Env::default(),
                conflict: false,
            };
            pilot.send_resume(resume, cx);
        });
    });
    cx.run_until_parked();
    let _ = take_recorded(chat_id);
    cx.read(|cx| {
        let run = pilot.read(cx).runs.get(&ISSUE)?;
        run.chat_id.clone()
    })
}

#[creso_kit::test]
fn an_agent_that_went_on_without_the_editor_keeps_its_run(cx: &TestAppContext) {
    let new_chat = "chat-1";
    for (chat, works_in) in [
        ("idle", "idle"),
        (STILL_WORKS, STILL_WORKS),
        (QUEUES, new_chat),
        (GONE, new_chat),
    ] {
        assert_eq!(continued(chat, cx).as_deref(), Some(works_in), "{chat}");
    }
}

#[creso_kit::test]
fn fallback_switches_existing_chat_in_place_with_target_entry_and_takeover_prompt(
    cx: &TestAppContext,
) {
    let chat_id = "fallback-chat";
    let _ = take_recorded(chat_id);
    let providers = vec![
        provider(ProviderId::Claude, Some("home"), Some("opus")),
        provider(ProviderId::Codex, Some("work"), Some("gpt-5.4")),
    ];
    let pilot = setup_run(
        chat_id,
        providers,
        |run| {
            run.chat_id = Some(chat_id.to_owned());
            run.last_chat_entry = Some(0);
            run.provider = Some(ProviderId::Claude);
            run.last_failure = Some((ProviderId::Claude, FailureKind::UsageLimit));
            run.interrupted = Some((ProviderId::Claude, FailureKind::UsageLimit));
        },
        cx,
    );
    cx.update(|cx| {
        pilot.update(cx, |pilot, cx| pilot.start_entry(ISSUE, 1, false, cx));
    });
    cx.run_until_parked();

    let (continued, started, _) = take_recorded(chat_id);
    assert!(started.is_empty(), "must not open a new chat: {started:?}");
    assert_eq!(continued.len(), 1, "expected one continue_chat call");
    let Some(next) = continued.first() else {
        return;
    };
    assert_eq!(next.chat_id, chat_id);
    assert_eq!(next.provider, ProviderId::Codex);
    assert_eq!(next.profile_id.as_deref(), Some("work"));
    assert_eq!(next.model.as_deref(), Some("gpt-5.4"));
    assert!(
        next.prompt
            .starts_with("Claude Code stopped working on issue #7 (usage limit reached).")
    );
    assert!(
        next.prompt
            .contains("PILOT-RESULT: done | blocked | failed")
    );
    cx.read(|cx| {
        let run = pilot.read(cx).runs.get(&ISSUE);
        assert_eq!(run.and_then(|r| r.chat_id.as_deref()), Some(chat_id));
        assert_eq!(run.and_then(|r| r.provider), Some(ProviderId::Codex));
        assert_eq!(run.and_then(|r| r.last_chat_entry), Some(1));
    });
}

#[creso_kit::test]
fn conflict_resolution_fallback_switches_existing_chat_with_conflict_prompt(cx: &TestAppContext) {
    let chat_id = "conflict-fallback-chat";
    let _ = take_recorded(chat_id);
    let providers = vec![
        provider(ProviderId::Claude, Some("home"), Some("opus")),
        provider(ProviderId::Codex, Some("work"), Some("gpt-5.4")),
    ];
    let pilot = setup_run(
        chat_id,
        providers,
        |run| {
            run.chat_id = Some(chat_id.to_owned());
            run.last_chat_entry = Some(0);
            run.provider = Some(ProviderId::Claude);
            run.last_failure = Some((ProviderId::Claude, FailureKind::UsageLimit));
            run.interrupted = Some((ProviderId::Claude, FailureKind::UsageLimit));
        },
        cx,
    );
    cx.update(|cx| {
        pilot.update(cx, |pilot, cx| pilot.start_entry(ISSUE, 1, true, cx));
    });
    cx.run_until_parked();

    let (continued, started, _) = take_recorded(chat_id);
    assert!(started.is_empty(), "must not open a new chat: {started:?}");
    assert_eq!(continued.len(), 1);
    let Some(next) = continued.first() else {
        return;
    };
    assert_eq!(next.chat_id, chat_id);
    assert_eq!(next.provider, ProviderId::Codex);
    assert_eq!(next.profile_id.as_deref(), Some("work"));
    assert_eq!(next.model.as_deref(), Some("gpt-5.4"));
    assert!(next.prompt.contains("rebase onto `origin/main`"));
}

#[creso_kit::test]
fn archived_chat_is_restored_before_switching_and_broken_restore_opens_new_chat(
    cx: &TestAppContext,
) {
    let _ = take_recorded(ARCHIVED);
    let providers = vec![provider(ProviderId::Codex, Some("work"), Some("gpt-5.4"))];
    let pilot = setup_run(
        ARCHIVED,
        providers.clone(),
        |run| {
            run.retry = Some(ResumePoint {
                chat_id: Some(ARCHIVED.to_owned()),
                reason: String::from("Checks failed."),
            });
        },
        cx,
    );
    cx.update(|cx| {
        pilot.update(cx, |pilot, cx| pilot.start_entry(ISSUE, 0, false, cx));
    });
    cx.run_until_parked();

    let (continued, started, restored) = take_recorded(ARCHIVED);
    assert_eq!(restored, [ARCHIVED]);
    assert_eq!(continued.len(), 2, "initial try + post-restore switch");
    assert_eq!(started.len(), 0, "must not open a new chat: {started:?}");
    cx.read(|cx| {
        let run = pilot.read(cx).runs.get(&ISSUE);
        assert_eq!(run.and_then(|r| r.chat_id.as_deref()), Some(ARCHIVED));
        assert_eq!(run.and_then(|r| r.provider), Some(ProviderId::Codex));
    });

    let _ = take_recorded(ARCHIVED_BROKEN);
    let broken = setup_run(
        ARCHIVED_BROKEN,
        providers,
        |run| {
            run.retry = Some(ResumePoint {
                chat_id: Some(ARCHIVED_BROKEN.to_owned()),
                reason: String::from("Checks failed."),
            });
        },
        cx,
    );
    cx.update(|cx| {
        broken.update(cx, |pilot, cx| pilot.start_entry(ISSUE, 0, false, cx));
    });
    cx.run_until_parked();
    let (_, started, _) = take_recorded(ARCHIVED_BROKEN);
    assert_eq!(started.len(), 1, "falls back to opening a new chat");
    cx.read(|cx| {
        let run = broken.read(cx).runs.get(&ISSUE);
        assert_eq!(run.and_then(|r| r.chat_id.as_deref()), Some("chat-1"));
    });
}

#[creso_kit::test]
fn unavailable_provider_keeps_existing_chat_for_the_next_provider(cx: &TestAppContext) {
    let chat_id = "keep-for-next";
    let _ = take_recorded(chat_id);
    let providers = vec![
        provider(ProviderId::Claude, None, None),
        // FakeHost returns AutomationCliMissing for Grok.
        provider(ProviderId::Grok, None, None),
        provider(ProviderId::Codex, Some("work"), Some("gpt-5.4")),
    ];
    let pilot = setup_run(
        chat_id,
        providers,
        |run| {
            run.chat_id = Some(chat_id.to_owned());
            run.last_chat_entry = Some(0);
            run.provider = Some(ProviderId::Claude);
            run.interrupted = Some((ProviderId::Claude, FailureKind::UsageLimit));
            run.last_failure = Some((ProviderId::Claude, FailureKind::UsageLimit));
        },
        cx,
    );
    cx.update(|cx| {
        pilot.update(cx, |pilot, cx| pilot.start_entry(ISSUE, 1, false, cx));
    });
    cx.run_until_parked();
    let _ = take_recorded(chat_id);
    // Grok was unavailable, so the existing chat must still be kept on the run.
    cx.read(|cx| {
        let run = pilot.read(cx).runs.get(&ISSUE);
        assert_eq!(run.and_then(|r| r.chat_id.as_deref()), Some(chat_id));
        assert_eq!(run.and_then(|r| r.last_chat_entry), Some(0));
    });
}

#[creso_kit::test]
fn reconnect_failure_keeps_existing_chat_without_retrying_broken_provider_in_new_chat(
    cx: &TestAppContext,
) {
    let chat_id = "keep-on-reconnect-fail";
    let _ = take_recorded(chat_id);
    let providers = vec![
        provider(ProviderId::Claude, None, None),
        // FakeHost returns ReconnectFailed for Cursor.
        provider(ProviderId::Cursor, None, None),
        provider(ProviderId::Codex, Some("work"), Some("gpt-5.4")),
    ];
    let pilot = setup_run(
        chat_id,
        providers,
        |run| {
            run.chat_id = Some(chat_id.to_owned());
            run.last_chat_entry = Some(0);
            run.provider = Some(ProviderId::Claude);
            run.interrupted = Some((ProviderId::Claude, FailureKind::UsageLimit));
            run.last_failure = Some((ProviderId::Claude, FailureKind::UsageLimit));
        },
        cx,
    );
    cx.update(|cx| {
        pilot.update(cx, |pilot, cx| pilot.start_entry(ISSUE, 1, false, cx));
    });
    cx.run_until_parked();
    let (_, started, _) = take_recorded(chat_id);
    assert_eq!(
        started.len(),
        0,
        "must not open a new chat on Cursor: {started:?}"
    );
    cx.read(|cx| {
        let run = pilot.read(cx).runs.get(&ISSUE);
        assert_eq!(run.and_then(|r| r.chat_id.as_deref()), Some(chat_id));
        assert_eq!(run.and_then(|r| r.last_chat_entry), Some(0));
    });
}

#[creso_kit::test]
fn empty_chat_after_connect_failure_gets_full_workflow_prompt_in_place(cx: &TestAppContext) {
    let _ = take_recorded(EMPTY);
    let providers = vec![
        provider(ProviderId::Claude, None, None),
        provider(ProviderId::Codex, Some("work"), Some("gpt-5.4")),
    ];
    let pilot = setup_run(
        EMPTY,
        providers,
        |run| {
            run.chat_id = Some(EMPTY.to_owned());
            run.last_chat_entry = Some(0);
            run.provider = Some(ProviderId::Claude);
            run.last_failure = Some((ProviderId::Claude, FailureKind::NotSignedIn));
            run.interrupted = Some((ProviderId::Claude, FailureKind::NotSignedIn));
        },
        cx,
    );
    cx.update(|cx| {
        pilot.update(cx, |pilot, cx| pilot.start_entry(ISSUE, 1, false, cx));
    });
    cx.run_until_parked();
    let (continued, started, _) = take_recorded(EMPTY);
    assert_eq!(started.len(), 0, "stays in the existing empty chat");
    assert_eq!(continued.len(), 1);
    let Some(next) = continued.first() else {
        return;
    };
    assert!(
        next.prompt
            .starts_with("Claude Code stopped working on this issue (not signed in)."),
        "{}",
        next.prompt
    );
    assert!(
        next.prompt.contains("gh issue view 7 --comments"),
        "full workflow prompt must be included when the chat is empty: {}",
        next.prompt
    );
}

#[creso_kit::test]
fn adopting_a_busy_left_behind_chat_attributes_the_turn_to_its_actual_provider(
    cx: &TestAppContext,
) {
    let _ = take_recorded(STILL_WORKS);
    let providers = vec![
        provider(ProviderId::Claude, None, None),
        provider(ProviderId::Codex, Some("work"), Some("gpt-5.4")),
    ];
    // Pilot picked Codex (index 1), but FakeHost reports STILL_WORKS is running Claude (index 0).
    let pilot = setup_run(
        STILL_WORKS,
        providers,
        |run| {
            run.retry = Some(ResumePoint {
                chat_id: Some(STILL_WORKS.to_owned()),
                reason: String::from("CresoEdit ended while the run was in progress."),
            });
        },
        cx,
    );
    cx.update(|cx| {
        pilot.update(cx, |pilot, cx| pilot.start_entry(ISSUE, 1, false, cx));
    });
    cx.run_until_parked();
    let _ = take_recorded(STILL_WORKS);
    cx.read(|cx| {
        let run = pilot.read(cx).runs.get(&ISSUE);
        assert_eq!(run.and_then(|r| r.chat_id.as_deref()), Some(STILL_WORKS));
        assert_eq!(run.and_then(|r| r.provider), Some(ProviderId::Claude));
        assert_eq!(run.and_then(|r| r.last_chat_entry), Some(0));
    });
}
