//! Permission requests and plans.

use creso_agents::hub::SessionCommand;
use creso_agents::{
    AgentEvent, AgentPlan, AgentRunState, ApprovalMode, PermissionOption, PermissionOptionKind,
    PermissionRequest, PlanDecision, ProviderId,
};

use creso_chats::context::Cx;
use creso_chats::words::ChatError;
use creso_remote::{RemoteCommand, Reply};

use super::{AgentRegistry, Stage, TestResult, finished, option, prompts, text};

pub(super) fn asks(local_id: u64, request_id: &str) -> AgentEvent {
    let option = |option_id: &str, kind| PermissionOption {
        option_id: option_id.into(),
        label: option_id.into(),
        kind,
    };
    AgentEvent::PermissionRequested {
        local_id,
        request: PermissionRequest {
            request_id: request_id.into(),
            title: "Run a command".into(),
            detail: String::new(),
            tool_name: None,
            command: Some("make".into()),
            file_path: None,
            crosses_sandbox_boundary: false,
            mcp_server: None,
            options: vec![
                option("yes", PermissionOptionKind::AllowOnce),
                option("no", PermissionOptionKind::RejectOnce),
            ],
        },
    }
}

pub(super) fn plans(local_id: u64, request_id: &str) -> AgentEvent {
    AgentEvent::PlanRequested {
        local_id,
        plan: AgentPlan {
            request_id: request_id.into(),
            tool_call_id: String::new(),
            name: Some("Plan".into()),
            overview: None,
            plan_markdown: "1. Do it".into(),
            todos: Vec::new(),
            phases: Vec::new(),
            decision: PlanDecision::Pending,
        },
    }
}

fn shown(stage: &Stage, id: u64) -> Result<Option<String>, Box<dyn std::error::Error>> {
    stage.chat(id, |chat| {
        let request = chat.pending_permission.as_ref();
        request.map(|request| request.request_id.clone())
    })
}

/// The answers to permission requests among the commands `id` got.
pub(super) fn answers(stage: &Stage, id: u64) -> Vec<(String, String)> {
    let commands = stage.agents.commands(id).into_iter();
    commands
        .filter_map(|command| match command {
            SessionCommand::RespondPermission {
                request_id,
                option_id,
            } => Some((request_id, option_id)),
            _ => None,
        })
        .collect()
}

/// The answers to plans among the commands `id` got.
fn plan_answers(commands: &[SessionCommand]) -> Vec<(&str, bool)> {
    let answer = |command| match command {
        &SessionCommand::RespondPlan {
            ref request_id,
            accepted,
            ..
        } => Some((request_id.as_str(), accepted)),
        _ => None,
    };
    commands.iter().filter_map(answer).collect()
}

fn answer(stage: &Stage, id: u64, request_id: &str, option_id: &str) -> TestResult {
    let (request_id, option_id) = (request_id.to_owned(), option_id.to_owned());
    stage.run(|cx| {
        AgentRegistry::respond_permission(&stage.project, id, request_id, option_id, cx)
    })?;
    Ok(())
}

/// Answers the plan that is open now.
fn review(stage: &Stage, id: u64, accepted: bool) -> TestResult {
    let open = stage.chat(id, |chat| chat.pending_plan.clone())?;
    let plan = open.ok_or("no open plan")?.request_id;
    stage.run(|cx| AgentRegistry::respond_plan(&stage.project, id, &plan, accepted, None, cx))?;
    stage.settle();
    Ok(())
}

#[test]
fn permission_requests_are_shown_one_after_the_other() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "build")?;
    stage.say(asks(id, "a"))?;
    stage.say(asks(id, "b"))?;
    assert_eq!(stage.state(id)?, AgentRunState::WaitingForApproval);
    assert_eq!(shown(&stage, id)?.as_deref(), Some("a"));
    assert!(stage.agents.commands(id).is_empty());

    answer(&stage, id, "a", "yes")?;
    assert_eq!(answers(&stage, id), [("a".into(), "yes".into())]);
    assert_eq!(stage.state(id)?, AgentRunState::WaitingForApproval);
    assert_eq!(shown(&stage, id)?.as_deref(), Some("b"));
    answer(&stage, id, "b", "no")?;
    assert_eq!(answers(&stage, id), [("b".into(), "no".into())]);
    assert_eq!(stage.state(id)?, AgentRunState::Working);
    assert_eq!(shown(&stage, id)?, None);
    Ok(())
}

#[test]
fn the_end_of_a_turn_drops_its_open_request() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "build")?;
    stage.say(asks(id, "a"))?;
    stage.say(finished(id))?;
    assert_eq!(shown(&stage, id)?, None);
    assert_eq!(stage.state(id)?, AgentRunState::Idle);
    Ok(())
}

#[test]
fn automatic_approval_answers_without_showing_the_request() -> TestResult {
    let stage = Stage::with_profiles(|profiles, _| {
        profiles.approval_mode = ApprovalMode::AutoApprove;
        Ok(())
    })?;
    let id = stage.working(ProviderId::Claude, "build")?;
    stage.say(asks(id, "a"))?;
    assert_eq!(answers(&stage, id), [("a".into(), "yes".into())]);
    assert_eq!(shown(&stage, id)?, None);
    assert_eq!(stage.state(id)?, AgentRunState::Working);
    Ok(())
}

#[test]
fn an_accepted_plan_continues_in_the_same_turn() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Cursor, "plan it")?;
    stage.edit(id, |chat| {
        chat.config_options = vec![option("mode", "mode", "plan", &["plan", "agent"])].into();
    })?;
    stage.say(plans(id, "plan-1"))?;
    assert_eq!(stage.state(id)?, AgentRunState::WaitingForApproval);
    review(&stage, id, true)?;
    let commands = stage.agents.commands(id);
    assert_eq!(plan_answers(&commands), [("plan-1", true)]);
    assert!(commands.iter().any(|command| matches!(command,
        SessionCommand::SetConfigOption { option_id, value } if option_id == "mode" && value == "agent")));
    assert_eq!(stage.state(id)?, AgentRunState::Working);
    stage.say(text(id, "doing it"))?;
    stage.say(finished(id))?;
    let decision = stage.chat(id, |chat| {
        chat.find_plan("plan-1").map(|plan| plan.decision)
    })?;
    assert_eq!(decision, Some(PlanDecision::Accepted));
    Ok(())
}

#[test]
fn a_plan_accepted_after_its_turn_starts_a_new_one() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Cursor, "plan it")?;
    stage.enqueue(id, "and then")?;
    stage.say(plans(id, "plan-1"))?;
    stage.say(finished(id))?;
    assert_eq!(stage.state(id)?, AgentRunState::WaitingForApproval);
    assert!(stage.agents.commands(id).is_empty());

    review(&stage, id, true)?;
    let commands = stage.agents.commands(id);
    assert_eq!(plan_answers(&commands), [("plan-1", true)]);
    assert_eq!(
        prompts(&commands),
        [creso_agents::hub::PLAN_CONTINUE_PROMPT]
    );
    assert_eq!(stage.queued(id)?, ["and then"]);
    Ok(())
}

#[test]
fn a_rejected_plan_goes_on_with_the_queue() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Cursor, "plan it")?;
    stage.enqueue(id, "something else")?;
    stage.say(plans(id, "plan-1"))?;
    stage.say(finished(id))?;
    review(&stage, id, false)?;
    let commands = stage.agents.commands(id);
    assert_eq!(plan_answers(&commands), [("plan-1", false)]);
    assert_eq!(prompts(&commands), ["something else"]);
    Ok(())
}

/// The error an answer to `request_id` gets.
fn refused(stage: &Stage, id: u64, request_id: &str) -> Option<ChatError> {
    let answer = |cx: &mut Cx<'_>| {
        AgentRegistry::respond_permission(&stage.project, id, request_id.into(), "yes".into(), cx)
    };
    stage.run(answer).err()
}

#[test]
fn an_answer_to_a_closed_permission_request_is_refused() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "build")?;
    stage.say(asks(id, "a"))?;
    answer(&stage, id, "a", "no")?;
    stage.say(asks(id, "b"))?;
    assert_eq!(answers(&stage, id), [("a".into(), "no".into())]);

    assert_eq!(refused(&stage, id, "a"), Some(ChatError::AlreadyAnswered));
    assert!(stage.agents.commands(id).is_empty());
    assert_eq!(shown(&stage, id)?.as_deref(), Some("b"));
    assert_eq!(stage.state(id)?, AgentRunState::WaitingForApproval);

    // The end of the turn closes the request as well.
    stage.say(finished(id))?;
    assert_eq!(refused(&stage, id, "b"), Some(ChatError::AlreadyAnswered));
    assert_eq!(stage.state(id)?, AgentRunState::Idle);
    Ok(())
}

#[test]
fn an_answer_to_an_older_plan_does_not_count_for_the_open_one() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Cursor, "plan it")?;
    stage.say(plans(id, "plan-1"))?;
    review(&stage, id, false)?;
    stage.say(plans(id, "plan-2"))?;
    drop(stage.agents.commands(id));

    let (chat_id, workspace_id) = (
        stage.chat(id, |chat| chat.chat_id.clone())?,
        stage
            .registry(|registry| Some(registry.workspace(&stage.project)?.workspace_id.clone()))
            .ok_or("no project")?,
    );
    let from_phone = |request_id: &str| {
        let (reply, answer) = Reply::new();
        let command = RemoteCommand::RespondPlan {
            workspace_id: workspace_id.clone(),
            chat_id: chat_id.clone(),
            request_id: request_id.into(),
            accepted: true,
            reason: None,
            reply: Some(reply),
        };
        stage.run(|cx| AgentRegistry::handle_remote_command(command, cx));
        answer.try_recv()
    };
    let older = from_phone("plan-1")?;
    assert!(
        older.is_err_and(|error| error.contains("already answered")),
        "the phone is told"
    );
    assert_eq!(plan_answers(&stage.agents.commands(id)), []);
    let open = stage.chat(id, |chat| chat.open_plan().map(ToOwned::to_owned))?;
    assert_eq!(open.as_deref(), Some("plan-2"));

    assert_eq!(from_phone("plan-2")?, Ok(()));
    let commands = stage.agents.commands(id);
    assert_eq!(plan_answers(&commands), [("plan-2", true)]);
    assert!(from_phone("plan-2")?.is_err(), "answered twice");
    Ok(())
}
