//! Continuing the chat of an earlier run.

use std::path::Path;

use creso_agents::ProviderId;
use creso_github::{IssueState, IssueSummary};
use creso_kit::TestAppContext;
use creso_pilot::{FleetEvent, PilotProvider};

use super::{Resume, ResumeOf};
use crate::automation::fake::{FakeHost, GONE, QUEUES, STILL_WORKS};
use crate::automation::{self, Env};
use crate::pilot::PilotHub;
use crate::pilot::project::CurrentRun;

const ISSUE: u64 = 7;

/// The chat the run of the issue works in after it tried to continue `chat_id`.
fn continued(chat_id: &str, cx: &TestAppContext) -> Option<String> {
    let project = format!("/tmp/creso-pilot-chat-start-test/{chat_id}");
    let pilot = cx.update(|cx| {
        automation::install(&FakeHost, cx);
        PilotHub::project(Path::new(&project), cx)
    });
    cx.update(|cx| {
        pilot.update(cx, |pilot, cx| {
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
            let provider = PilotProvider {
                provider: ProviderId::Claude,
                profile_id: None,
                model: None,
                thinking: None,
                priority: 0,
            };
            let run = CurrentRun::new(issue, 1, vec![provider]);
            pilot.runs.insert(ISSUE, run);
            let resume = Resume {
                of: ResumeOf::Retry,
                issue: ISSUE,
                chat_id: chat_id.to_owned(),
                provider: ProviderId::Claude,
                index: 0,
                prompt: String::from("Go on"),
                env: Env::default(),
                conflict: false,
            };
            pilot.send_resume(resume, cx);
        });
    });
    cx.run_until_parked();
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
