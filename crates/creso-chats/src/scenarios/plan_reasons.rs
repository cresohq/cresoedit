//! A plan rejected from the phone with a reason for the agent.

use async_channel::Receiver;
use creso_agents::hub::SessionCommand;
use creso_agents::{
    AgentEvent, AgentRunState, ChatMessageRole, PermissionOption, PermissionOptionKind,
    PlanDecision, ProviderId,
};
use creso_remote::{RemoteCommand, Reply};

use super::delivery::{allow_saving, block_saving};
use super::questions::{answers, asks, plans};
use super::{AgentRegistry, Stage, TestResult, ended, finished, prompts, saved_chats, text};

const REASON: &str = "Keep the old parser";

/// The permission request Claude Code sends for a plan.
fn asks_about_plan(id: u64, request_id: &str) -> AgentEvent {
    let mut event = asks(id, request_id);
    if let AgentEvent::PermissionRequested { request, .. } = &mut event {
        let option = |option_id: &str, kind| PermissionOption {
            option_id: option_id.into(),
            label: option_id.into(),
            kind,
        };
        request.options = vec![
            option("exit-plan-default", PermissionOptionKind::AllowOnce),
            option("reject", PermissionOptionKind::RejectOnce),
        ];
    }
    event
}

/// Rejects `request_id` like a phone. The answer comes once the reason is saved.
fn reject(
    stage: &Stage,
    id: u64,
    request_id: &str,
    reason: &str,
) -> Result<Receiver<Result<(), String>>, Box<dyn std::error::Error>> {
    let (reply, answer) = Reply::new();
    let workspace = stage.registry(|registry| {
        let project = registry.workspace(&stage.project)?;
        Some(project.workspace_id.clone())
    });
    let command = RemoteCommand::RespondPlan {
        workspace_id: workspace.ok_or("no project")?,
        chat_id: stage.chat(id, |chat| chat.chat_id.clone())?,
        request_id: request_id.into(),
        accepted: false,
        reason: Some(reason.into()),
        reply: Some(reply),
    };
    stage.run(|cx| AgentRegistry::handle_remote_command(command, cx));
    Ok(answer)
}

/// The rejections of plans among `commands`, with their reasons.
fn rejections(commands: &[SessionCommand]) -> Vec<(&str, Option<&str>)> {
    let rejection = |command| match command {
        &SessionCommand::RespondPlan {
            ref request_id,
            accepted: false,
            ref reason,
        } => Some((request_id.as_str(), reason.as_deref())),
        _ => None,
    };
    commands.iter().filter_map(rejection).collect()
}

fn reasons_taken_for(stage: &Stage, id: u64) -> Result<Option<String>, Box<dyn std::error::Error>> {
    stage.chat(id, |chat| {
        chat.takes_rejection_reason().map(ToOwned::to_owned)
    })
}

#[test]
fn cursor_gets_the_reason_with_the_rejection_and_the_chat_shows_it() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Cursor, "plan it")?;
    stage.enqueue(id, "and then")?;
    stage.say(plans(id, "plan-1"))?;
    assert_eq!(reasons_taken_for(&stage, id)?.as_deref(), Some("plan-1"));

    let answer = reject(&stage, id, "plan-1", &format!("  {REASON}\n"))?;
    stage.settle();
    assert_eq!(answer.try_recv()?, Ok(()));
    let commands = stage.agents.commands(id);
    assert_eq!(rejections(&commands), [("plan-1", Some(REASON))]);
    assert_eq!(prompts(&commands), [] as [&str; 0], "not a second time");
    assert_eq!(stage.state(id)?, AgentRunState::Working);
    assert_eq!(stage.queued(id)?, ["and then"]);
    assert_eq!(reasons_taken_for(&stage, id)?, None);

    // The agent goes on below the reason.
    stage.say(text(id, "a new plan"))?;
    assert_eq!(stage.texts(id)?, ["plan it", "", REASON, "a new plan"]);
    let reason = stage.chat(id, |chat| chat.messages.get(2).map(|message| message.role))?;
    assert_eq!(reason, Some(ChatMessageRole::User));
    let decision = stage.chat(id, |chat| {
        chat.find_plan("plan-1").map(|plan| plan.decision)
    })?;
    assert_eq!(decision, Some(PlanDecision::Rejected));
    Ok(())
}

/// Nobody reads the answer to a plan any more once its turn is over.
#[test]
fn after_the_turn_of_the_plan_the_reason_is_the_next_message() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Cursor, "plan it")?;
    stage.enqueue(id, "and then")?;
    stage.say(plans(id, "plan-1"))?;
    stage.say(finished(id))?;
    let answer = reject(&stage, id, "plan-1", REASON)?;
    stage.settle();
    assert_eq!(answer.try_recv()?, Ok(()));
    let commands = stage.agents.commands(id);
    assert_eq!(rejections(&commands), [("plan-1", None)]);
    assert_eq!(prompts(&commands), [REASON]);
    assert_eq!(stage.queued(id)?, ["and then"]);
    Ok(())
}

/// A turn that the user just stopped no longer reads the answer either.
#[test]
fn after_a_stop_the_reason_is_the_next_message() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Cursor, "plan it")?;
    stage.say(plans(id, "plan-1"))?;
    stage.run(|cx| AgentRegistry::cancel_turn(&stage.project, id, cx))?;
    let answer = reject(&stage, id, "plan-1", REASON)?;
    stage.settle();
    assert_eq!(answer.try_recv()?, Ok(()));
    stage.say(ended(id, "cancelled"))?;
    let commands = stage.agents.commands(id);
    assert_eq!(rejections(&commands), [("plan-1", None)]);
    assert_eq!(prompts(&commands), [REASON]);

    // The next turn reads its answers again.
    stage.say(plans(id, "plan-2"))?;
    reject(&stage, id, "plan-2", REASON)?;
    stage.settle();
    let commands = stage.agents.commands(id);
    assert_eq!(
        rejections(&commands).last(),
        Some(&("plan-2", Some(REASON)))
    );
    Ok(())
}

/// Claude Code ends its turn as cancelled after a rejection, which stops the other messages.
#[test]
fn claude_gets_the_reason_as_the_next_message() -> TestResult {
    for reason_to_stop in ["cancelled", "end_turn"] {
        let stage = Stage::new()?;
        let id = stage.working(ProviderId::Claude, "plan it")?;
        stage.enqueue(id, "and then")?;
        stage.say(asks_about_plan(id, "7"))?;
        assert_eq!(reasons_taken_for(&stage, id)?.as_deref(), Some("7"));

        let answer = reject(&stage, id, "7", REASON)?;
        stage.settle();
        assert_eq!(answer.try_recv()?, Ok(()));
        assert_eq!(answers(&stage, id), [("7".into(), "reject".into())]);
        assert_eq!(stage.queued(id)?, [REASON, "and then"]);

        stage.say(ended(id, reason_to_stop))?;
        let commands = stage.agents.commands(id);
        assert_eq!(prompts(&commands), [REASON], "{reason_to_stop}");
        assert_eq!(stage.queued(id)?, ["and then"], "{reason_to_stop}");
        assert_eq!(stage.texts(id)?.last().map(String::as_str), Some(REASON));
    }
    Ok(())
}

#[test]
fn other_permission_requests_take_no_reason() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "build")?;
    stage.say(asks(id, "a"))?;
    assert_eq!(reasons_taken_for(&stage, id)?, None);
    let answer = reject(&stage, id, "a", REASON)?;
    stage.settle();
    assert!(answer.try_recv()?.is_err());
    assert_eq!(answers(&stage, id), []);
    assert_eq!(stage.queued(id)?, [] as [&str; 0]);
    Ok(())
}

#[test]
fn a_plan_answered_while_the_reason_is_saved_takes_it_back() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Cursor, "plan it")?;
    stage.say(plans(id, "plan-1"))?;
    let answer = reject(&stage, id, "plan-1", REASON)?;
    assert!(answer.try_recv().is_err(), "saved first");
    assert!(stage.agents.commands(id).is_empty(), "saved first");
    stage.run(|cx| AgentRegistry::respond_plan(&stage.project, id, "plan-1", true, None, cx))?;
    stage.settle();
    let told = answer.try_recv()?;
    assert!(told.is_err_and(|error| error.contains("already answered")));
    let commands = stage.agents.commands(id);
    assert_eq!(rejections(&commands), []);
    assert_eq!(stage.queued(id)?, [] as [&str; 0]);
    assert_eq!(stage.texts(id)?, ["plan it", ""]);
    Ok(())
}

/// The phone asks again when an answer got lost.
#[test]
fn a_repeated_rejection_is_carried_out_once() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Cursor, "plan it")?;
    stage.say(plans(id, "plan-1"))?;
    let first = reject(&stage, id, "plan-1", REASON)?;
    let meanwhile = reject(&stage, id, "plan-1", REASON)?;
    let other = reject(&stage, id, "plan-1", "Something else")?;
    stage.settle();
    let later = reject(&stage, id, "plan-1", REASON)?;
    let late_other = reject(&stage, id, "plan-1", "Something else")?;
    stage.settle();
    for (name, answer) in [("first", first), ("meanwhile", meanwhile), ("later", later)] {
        assert_eq!(answer.try_recv()?, Ok(()), "{name}");
    }
    for (name, answer) in [("other", other), ("late other", late_other)] {
        assert!(answer.try_recv()?.is_err(), "{name}");
    }
    let commands = stage.agents.commands(id);
    assert_eq!(rejections(&commands), [("plan-1", Some(REASON))]);
    assert_eq!(stage.texts(id)?, ["plan it", "", REASON]);
    Ok(())
}

#[test]
fn a_reason_that_cannot_be_saved_leaves_the_plan_open() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Cursor, "plan it")?;
    stage.say(plans(id, "plan-1"))?;
    block_saving(&stage)?;
    let answer = reject(&stage, id, "plan-1", REASON)?;
    stage.settle();
    assert!(answer.try_recv()?.is_err());
    assert!(stage.agents.commands(id).is_empty());
    assert_eq!(reasons_taken_for(&stage, id)?.as_deref(), Some("plan-1"));
    assert_eq!(stage.queued(id)?, [] as [&str; 0]);
    allow_saving(&stage)
}

/// The phone asks again after a crash that took its answer. The new manager no longer knows the
/// rejection, but the chat has the reason, which tells the phone that it arrived.
#[test]
fn after_a_crash_the_chat_has_the_reason_once() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "plan it")?;
    stage.say(asks_about_plan(id, "7"))?;
    reject(&stage, id, "7", REASON)?;
    stage.settle();
    let saved = saved_chats(&stage).chats;
    assert_eq!(saved.first().map(|chat| chat.queue.prompts.len()), Some(1));
    let stage = stage.crash();
    let id = stage.only_chat()?;
    let again = reject(&stage, id, "7", REASON)?;
    stage.settle();
    assert!(again.try_recv()?.is_err());
    let mut shown = stage.queued(id)?;
    shown.extend(stage.texts(id)?);
    assert_eq!(shown.iter().filter(|text| *text == REASON).count(), 1);
    Ok(())
}
