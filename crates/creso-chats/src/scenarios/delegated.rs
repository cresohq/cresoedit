//! Subtasks an agent hands to another one, and chats nobody watches.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, sync_channel};

use creso_agents::creso_mcp::delegation::DelegationRequest;
use creso_agents::delegation::DelegationCall;
use creso_agents::hub::SessionCommand;
use creso_agents::{AgentEvent, AgentRunState, ApprovalMode, ProviderId, SessionAccess};
use creso_core::agent_delegation::{AgentDelegationSettings, DelegationTarget};
use serde_json::{Value, json};

use creso_chats::words::ChatError;

use super::questions::{answers, asks};
use super::{
    AgentRegistry, Stage, TestResult, TurnEnd, UnattendedChat, connected, finished, prompts, text,
};

type Answer = Receiver<Result<Value, String>>;
type Ends = Rc<RefCell<Vec<TurnEnd>>>;

/// The agent of `id` hands "look" to Codex.
fn delegate(stage: &Stage, id: u64) -> Result<Answer, Box<dyn std::error::Error>> {
    stage.edit(id, |chat| chat.delegation.enabled = true)?;
    let chat_id = stage.chat(id, |chat| chat.chat_id.clone())?;
    let target: DelegationTarget = serde_json::from_value(json!({"provider": "codex"}))?;
    let (reply, answer) = sync_channel(1);
    let call = DelegationCall {
        project: stage.project.clone(),
        chat_id,
        request: DelegationRequest::parse("delegate_task", &json!({"task": "look"}))?,
        settings: AgentDelegationSettings {
            enabled: true,
            targets: vec![target],
            ..AgentDelegationSettings::default()
        },
        reply,
    };
    stage.run(|cx| AgentRegistry::delegate(call, cx));
    stage.settle();
    Ok(answer)
}

#[test]
fn a_subagent_answers_the_agent_that_asked() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "big task")?;
    let answer = delegate(&stage, id)?;
    let [_, child] = stage.agents.started()[..] else {
        return Err(format!("no subagent: {:?}", stage.agents.started()).into());
    };
    assert!(stage.chat(child, |chat| chat.ephemeral)?);
    assert_eq!(stage.chat(id, |chat| chat.delegation.active)?, 1);
    stage.say(connected(child))?;
    let commands = stage.agents.commands(child);
    assert!(
        prompts(&commands)
            .iter()
            .any(|prompt| prompt.contains("look"))
    );
    assert!(answer.try_recv().is_err());

    stage.say(text(child, "found it"))?;
    stage.say(finished(child))?;
    let result = answer.try_recv()??;
    assert!(result.to_string().contains("found it"), "{result}");
    assert_eq!(stage.chat(id, |chat| chat.delegation.active)?, 0);
    assert_eq!(stage.state(id)?, AgentRunState::Working);
    Ok(())
}

#[test]
fn a_subagents_request_is_answered_once_in_the_chat_that_asked() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "big task")?;
    let _answer = delegate(&stage, id)?;
    let child = stage
        .agents
        .started()
        .last()
        .copied()
        .ok_or("no subagent")?;
    stage.say(connected(child))?;
    drop(stage.agents.commands(child));
    stage.say(asks(child, "a"))?;
    let shown = stage.chat(id, |chat| chat.pending_permission.clone())?;
    let request = shown.ok_or("not shown in the chat")?.request_id;
    let allow = || {
        let (request, option) = (request.clone(), "yes".into());
        stage.run(|cx| AgentRegistry::respond_permission(&stage.project, id, request, option, cx))
    };
    allow()?;
    assert_eq!(answers(&stage, child), [("a".into(), "yes".into())]);
    assert_eq!(allow(), Err(ChatError::AlreadyAnswered));
    assert_eq!(answers(&stage, child), []);
    Ok(())
}

#[test]
fn stopping_the_chat_stops_its_subagent() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "big task")?;
    let answer = delegate(&stage, id)?;
    let child = stage
        .agents
        .started()
        .last()
        .copied()
        .ok_or("no subagent")?;
    stage.say(connected(child))?;
    let _ = stage.agents.commands(child);
    stage.run(|cx| AgentRegistry::cancel_turn(&stage.project, id, cx))?;
    stage.settle();
    assert!(answer.try_recv().is_ok());
    let commands = stage.agents.commands(child);
    let stopped = commands
        .iter()
        .any(|command| matches!(command, SessionCommand::CancelTurn | SessionCommand::Close));
    assert!(stopped, "{commands:?}");
    assert_eq!(stage.chat(id, |chat| chat.delegation.active)?, 0);
    Ok(())
}

/// Starts an unattended chat and collects how its turn ends.
fn unattended(stage: &Stage) -> Result<(u64, Ends), Box<dyn std::error::Error>> {
    let ends = Rc::new(RefCell::new(Vec::new()));
    let watch = Rc::clone(&ends);
    let created = stage.run(|cx| {
        let chat = UnattendedChat {
            project: stage.project.clone(),
            run_cwd: stage.project.clone(),
            provider: ProviderId::Claude,
            profile_id: None,
            model: None,
            initial_config: None,
            prompt: "do it".into(),
            title: "Run".into(),
            full_auto: true,
            env: creso_chats_client::protocol::Env(vec![("KEY".into(), "value".into())]),
        };
        let created = AgentRegistry::create_unattended_chat(chat, cx);
        if let Ok(created) = &created {
            AgentRegistry::watch_pilot_turn_end(
                &stage.project,
                created.chat_id.clone(),
                move |end, _| watch.borrow_mut().push(end),
                cx,
            );
        }
        created
    });
    Ok((created.map_err(|err| format!("{err:?}"))?.local_id, ends))
}

#[test]
fn an_unattended_chat_reports_its_end_and_becomes_a_normal_one() -> TestResult {
    let stage = Stage::new()?;
    let (id, ends) = unattended(&stage)?;
    let spec = stage.agents.spec(id).ok_or("not started")?;
    assert_eq!(spec.access, SessionAccess::Unattended);
    assert_eq!(spec.approval_mode, ApprovalMode::AutoApprove);
    assert!(spec.extra_env.contains(&("KEY".into(), "value".into())));
    stage.say(connected(id))?;
    assert_eq!(prompts(&stage.agents.commands(id)), ["do it"]);
    stage.say(text(id, "did it"))?;
    assert!(ends.borrow().is_empty());
    stage.say(finished(id))?;
    let ends = ends.borrow();
    let [end] = ends.as_slice() else {
        return Err(format!("not one end: {ends:?}").into());
    };
    assert!(end.ok && !end.cancelled, "{end:?}");
    assert_eq!(end.final_text, "did it");
    let (automatic, open) = stage.chat(id, |chat| (chat.full_auto, chat.hub_connected))?;
    assert!(!automatic && !open);
    Ok(())
}

#[test]
fn an_unattended_chat_reports_a_crash() -> TestResult {
    let stage = Stage::new()?;
    let (id, ends) = unattended(&stage)?;
    stage.say(connected(id))?;
    stage.say(AgentEvent::Exited {
        local_id: id,
        exit_code: Some(1),
    })?;
    let ends = ends.borrow();
    assert!(
        matches!(ends.as_slice(), [end] if !end.ok && end.error.is_some()),
        "{ends:?}"
    );
    Ok(())
}
