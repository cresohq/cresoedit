//! Setup changes an agent proposes (#724): the dialog and phones show the same proposal, the
//! first answer counts, and the other side closes.
//!
//! Checks the behavior in a real window, without baseline entries.

use std::path::PathBuf;

use creso_agents::creso_mcp::ToolAccess;
use creso_agents::creso_mcp::model::CallerIdentity;
use creso_chats_client::protocol::{SetupAnswer, SetupQuestion};
use creso_chats_client::words::ChatError;
use creso_kit::{Task, TestAppContext};
use futures_util::FutureExt as _;
use serde_json::json;

use super::super::fixture::{Harness, OpenFile};
use crate::agent_setup::{answer, close_all};

fn boot(scenario: &str, cx: &TestAppContext) -> Harness {
    let allow = |config: &mut creso_core::AppConfig| {
        config.cresoedit_mcp_server = true;
        config.agent_setup_changes = true;
        config.agent_setup_mcp_servers = true;
        config.terminal.font_size = 13.0;
    };
    Harness::boot_with(scenario, OpenFile::Main, allow, cx)
}

/// Asks about the proposal `id` like the chat logic.
fn ask(id: &str, question: SetupQuestion, cx: &TestAppContext) -> Task<SetupAnswer> {
    let asked = cx.update(|cx| answer(id.to_owned(), question, cx));
    cx.run_until_parked();
    asked
}

fn now(asked: Task<SetupAnswer>) -> Option<SetupAnswer> {
    asked.now_or_never()
}

/// Shows a larger terminal font and a new MCP server as the proposal `id`. Returns the question
/// about the decision.
fn show(id: &str, harness: &Harness, cx: &TestAppContext) -> Task<SetupAnswer> {
    let access = ToolAccess {
        propose: true,
        propose_mcp: true,
        ..ToolAccess::default()
    };
    let caller = CallerIdentity {
        chat_id: String::from("chat"),
        project_root: PathBuf::from("/nonexistent/agent-setup"),
        cwd: PathBuf::from("/nonexistent/agent-setup"),
        access,
    };
    let arguments = json!({
        "reason": "Larger text",
        "changes": [
            { "type": "setting", "key": "terminal.font_size", "value": 15 },
            { "type": "mcp_server", "key": "docs", "command": "npx" }
        ]
    });
    let asked = ask(id, SetupQuestion::Show { caller, arguments }, cx);
    let shown = now(asked);
    assert!(matches!(shown, Some(SetupAnswer::Shown(_))), "{shown:?}");
    let Some(SetupAnswer::Shown(proposal)) = &shown else {
        return Task::ready(SetupAnswer::NoWindow);
    };
    assert_eq!(proposal.request_id, id);
    assert_eq!(proposal.reason.as_deref(), Some("Larger text"));
    let changes = proposal.changes.iter();
    let changes = changes.map(|change| {
        (
            change.old.as_deref(),
            change.new.as_str(),
            change.on_computer,
        )
    });
    assert!(
        matches!(
            changes.collect::<Vec<_>>().as_slice(),
            [(Some(_), "15", false), (None, _, true)]
        ),
        "{proposal:?}"
    );
    cx.run_until_parked();
    assert!(harness.has_dialog(cx), "the computer shows it too");
    ask(id, SetupQuestion::Decision, cx)
}

fn font_size(harness: &Harness, cx: &TestAppContext) -> f32 {
    harness.read_workspace(cx, |workspace, _| workspace.config.terminal.font_size)
}

fn phone(id: &str, checked: Option<Vec<usize>>, cx: &TestAppContext) -> Option<SetupAnswer> {
    now(ask(id, SetupQuestion::Answer(checked), cx))
}

const TOO_LATE: Option<SetupAnswer> = Some(SetupAnswer::Taken(Err(ChatError::AlreadyAnswered)));

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_phone_answers_a_proposal_and_the_dialog_closes(cx: &TestAppContext) {
    let harness = boot("agent_setup_phone", cx);
    let decision = show("first", &harness, cx);
    let refused = phone("first", Some(vec![0, 1]), cx);
    let only_here = Some(SetupAnswer::Taken(Err(ChatError::SetupOnComputer)));
    assert_eq!(refused, only_here, "no MCP server from a phone");
    assert!(harness.has_dialog(cx), "it is still open");

    let taken = phone("first", Some(vec![0]), cx);
    assert_eq!(taken, Some(SetupAnswer::Taken(Ok(()))));
    assert!(!harness.has_dialog(cx), "the dialog closed");
    assert_eq!(phone("first", None, cx), TOO_LATE);
    assert_eq!(now(decision), Some(SetupAnswer::Decided));
    let result = now(ask("first", SetupQuestion::Result, cx));
    assert!(
        matches!(&result, Some(SetupAnswer::Result(Ok(text))) if text.contains("\"applied\": 1")),
        "{result:?}"
    );
    assert!((font_size(&harness, cx) - 15.0).abs() < f32::EPSILON);

    // The chat was stopped at the same moment: the result is still there.
    let late = show("late", &harness, cx);
    assert_eq!(
        phone("late", Some(vec![0]), cx),
        Some(SetupAnswer::Taken(Ok(())))
    );
    drop(ask("late", SetupQuestion::Close, cx));
    assert_eq!(now(late), Some(SetupAnswer::Decided));
    let result = now(ask("late", SetupQuestion::Result, cx));
    assert!(
        matches!(result, Some(SetupAnswer::Result(Ok(_)))),
        "{result:?}"
    );

    let decision = show("second", &harness, cx);
    let taken = phone("second", None, cx);
    assert_eq!(taken, Some(SetupAnswer::Taken(Ok(()))));
    assert!(!harness.has_dialog(cx));
    assert_eq!(now(decision), Some(SetupAnswer::Decided));
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_proposal_answered_or_taken_back_on_the_computer_is_over(cx: &TestAppContext) {
    let harness = boot("agent_setup_computer", cx);
    let decision = show("clicked", &harness, cx);
    harness.click(cx, "agent-setup-reject");
    assert_eq!(phone("clicked", Some(vec![0]), cx), TOO_LATE);
    assert_eq!(now(decision), Some(SetupAnswer::Decided));
    let result = now(ask("clicked", SetupQuestion::Result, cx));
    assert!(
        matches!(&result, Some(SetupAnswer::Result(Ok(text))) if text.contains("\"rejected\": 2")),
        "{result:?}"
    );

    // Two chats ask at once: only the dialog of the stopped one closes.
    let stopped = show("stopped", &harness, cx);
    let other = show("other", &harness, cx);
    drop(ask("stopped", SetupQuestion::Close, cx));
    assert_eq!(now(stopped), Some(SetupAnswer::Closed));
    assert!(harness.has_dialog(cx), "the other one is still open");
    assert_eq!(phone("stopped", None, cx), TOO_LATE);
    // The chat manager is gone.
    cx.update(close_all);
    cx.run_until_parked();
    assert!(!harness.has_dialog(cx));
    assert_eq!(now(other), Some(SetupAnswer::Closed));
    assert!((font_size(&harness, cx) - 13.0).abs() < f32::EPSILON);

    let decision = show("window", &harness, cx);
    let closed = cx.update(|cx| {
        let window = harness.window;
        window.update(cx, |_, window, _| window.remove_window())
    });
    assert!(closed.is_ok(), "the window was open");
    cx.run_until_parked();
    assert_eq!(now(decision), Some(SetupAnswer::Gone));
}
