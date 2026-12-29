//! Streaming, queue, steering, and stopping.

use creso_agents::hub::SessionCommand;
use creso_agents::{
    AgentEvent, AgentRunState, ChatMessageRole, ProviderId, SteerOutcome, ToolCallInfo,
    ToolCallStatus,
};

use super::{AgentRegistry, Stage, TestResult, connected, ended, finished, prompts, text};

fn tool(status: ToolCallStatus) -> ToolCallInfo {
    ToolCallInfo {
        call_id: "call".into(),
        name: "read_file".into(),
        summary: "Read a file".into(),
        output: None,
        status,
        touched_files: Vec::new(),
        subagent: None,
        parent_call_id: None,
        mcp: None,
    }
}

#[test]
fn a_reply_streams_into_one_message() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.start(ProviderId::Claude, Some("hello"))?;
    assert_eq!(stage.state(id)?, AgentRunState::Connecting);
    assert!(stage.agents.commands(id).is_empty());

    stage.say(connected(id))?;
    assert_eq!(prompts(&stage.agents.commands(id)), ["hello"]);
    assert_eq!(stage.state(id)?, AgentRunState::Working);

    stage.say(AgentEvent::ThinkingDelta {
        local_id: id,
        delta: "hm".into(),
    })?;
    stage.say(text(id, "Hel"))?;
    stage.say(text(id, "lo."))?;
    for status in [ToolCallStatus::Running, ToolCallStatus::Completed] {
        stage.say(AgentEvent::ToolCallUpdated {
            local_id: id,
            tool_call: tool(status),
        })?;
    }
    stage.say(text(id, "Done."))?;
    let (thinking, tools, streaming) = stage.chat(id, |chat| {
        let reply = chat.messages.last();
        (
            reply.map(|reply| reply.thinking.clone()),
            reply.map(|reply| {
                let calls = reply.tool_calls.iter();
                calls.map(|call| call.status).collect::<Vec<_>>()
            }),
            reply.is_some_and(|reply| reply.is_streaming),
        )
    })?;
    assert_eq!(thinking.as_deref(), Some("hm"));
    assert_eq!(tools, Some(vec![ToolCallStatus::Completed]));
    assert!(streaming);

    stage.say(finished(id))?;
    assert_eq!(stage.state(id)?, AgentRunState::Idle);
    assert_eq!(
        stage.transcript(id)?,
        [
            (ChatMessageRole::User, "hello".into()),
            (ChatMessageRole::Assistant, "Hello.\n\nDone.".into()),
        ]
    );
    assert!(!stage.chat(id, |chat| chat.messages.iter().any(|m| m.is_streaming))?);
    Ok(())
}

#[test]
fn queued_prompts_go_out_one_per_turn() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    stage.enqueue(id, "two")?;
    stage.enqueue(id, "three")?;
    stage.settle();
    assert!(stage.agents.commands(id).is_empty());

    stage.say(finished(id))?;
    assert_eq!(prompts(&stage.agents.commands(id)), ["two"]);
    assert_eq!(stage.queued(id)?, ["three"]);
    stage.say(finished(id))?;
    assert_eq!(prompts(&stage.agents.commands(id)), ["three"]);
    stage.say(finished(id))?;
    assert!(stage.agents.commands(id).is_empty());
    assert_eq!(stage.texts(id)?, ["one", "two", "three"]);
    Ok(())
}

#[test]
fn a_failed_turn_shows_its_error_and_keeps_the_queue() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    stage.enqueue(id, "two")?;
    stage.say(AgentEvent::Error {
        local_id: id,
        message: "no network".into(),
    })?;
    assert_eq!(stage.state(id)?, AgentRunState::Error);
    let error = stage.chat(id, |chat| format!("{:?}", chat.last_error))?;
    assert!(error.contains("no network"), "{error}");
    stage.say(finished(id))?;
    assert_eq!(stage.queued(id)?, ["two"]);
    assert!(stage.agents.commands(id).is_empty());
    Ok(())
}

#[test]
fn steering_adds_a_message_to_the_running_turn() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    let steer = |prompt: &str, outcome| -> TestResult {
        let prompt_id = stage.enqueue(id, prompt)?;
        stage.run(|cx| AgentRegistry::steer_queued_prompt(&stage.project, id, prompt_id, cx));
        stage.settle();
        let commands = stage.agents.commands(id);
        assert!(
            matches!(commands.as_slice(), [SessionCommand::SteerPrompt { prompt_id: sent, prompt: text, .. }]
                if *sent == prompt_id && text == prompt),
            "{commands:?}"
        );
        assert_eq!(stage.queued(id)?, [] as [std::string::String; 0]);
        stage.say(AgentEvent::SteerFinished {
            local_id: id,
            prompt_id,
            outcome,
        })
    };

    stage.say(text(id, "before"))?;
    steer("also this", SteerOutcome::Injected)?;
    assert_eq!(stage.texts(id)?, ["one", "before", "also this"]);
    assert_eq!(stage.state(id)?, AgentRunState::Working);

    // The turn ended first: the message waits for the next one.
    steer("too late", SteerOutcome::Requeue)?;
    assert_eq!(stage.queued(id)?, ["too late"]);
    stage.say(finished(id))?;
    assert_eq!(prompts(&stage.agents.commands(id)), ["too late"]);

    // The answer comes after the end of the turn: the message goes out at once.
    let prompt_id = stage.enqueue(id, "even later")?;
    stage.run(|cx| AgentRegistry::steer_queued_prompt(&stage.project, id, prompt_id, cx));
    stage.settle();
    stage.say(finished(id))?;
    assert_eq!(prompts(&stage.agents.commands(id)), [] as [&str; 0]);
    stage.say(AgentEvent::SteerFinished {
        local_id: id,
        prompt_id,
        outcome: SteerOutcome::Requeue,
    })?;
    assert_eq!(prompts(&stage.agents.commands(id)), ["even later"]);
    Ok(())
}

#[test]
fn stopping_a_turn_leaves_a_note_and_pauses_the_queue() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    stage.enqueue(id, "two")?;
    let stop = || stage.run(|cx| AgentRegistry::cancel_turn(&stage.project, id, cx));
    stop()?;
    assert!(matches!(
        stage.agents.commands(id).as_slice(),
        [SessionCommand::CancelTurn]
    ));
    stage.say(ended(id, "cancelled"))?;
    assert_eq!(stage.state(id)?, AgentRunState::Idle);
    assert_eq!(
        stage.transcript(id)?.last(),
        Some(&(ChatMessageRole::System, "Stopped by user.".into()))
    );
    assert_eq!(stage.queued(id)?, ["two"]);
    assert!(stage.agents.commands(id).is_empty());

    // A second end of the same turn adds no second note.
    stage.say(ended(id, "cancelled"))?;
    assert_eq!(stage.texts(id)?, ["one", "Stopped by user."]);
    Ok(())
}

#[test]
fn send_now_stops_the_turn_and_sends_the_chosen_prompt() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    stage.enqueue(id, "two")?;
    let chosen = stage.enqueue(id, "three")?;
    stage.run(|cx| AgentRegistry::send_queued_prompt_now(&stage.project, id, chosen, false, cx))?;
    assert!(matches!(
        stage.agents.commands(id).as_slice(),
        [SessionCommand::CancelTurn]
    ));
    stage.say(ended(id, "cancelled"))?;
    assert_eq!(prompts(&stage.agents.commands(id)), ["three"]);
    assert_eq!(stage.queued(id)?, ["two"]);
    Ok(())
}

#[test]
fn a_crashed_agent_ends_the_turn_and_the_next_prompt_starts_it_again() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Claude)?;
    let again =
        stage.run(|cx| AgentRegistry::dispatch_prompt_now(&stage.project, id, "again", &[], cx));
    assert!(again);
    stage.say(AgentEvent::Exited {
        local_id: id,
        exit_code: Some(1),
    })?;
    assert_eq!(stage.state(id)?, AgentRunState::Error);
    assert!(!stage.chat(id, |chat| chat.hub_connected)?);

    let live = stage.run(|cx| AgentRegistry::ensure_session_connected(&stage.project, id, cx));
    assert_ne!(live, id);
    let resumed = stage
        .agents
        .spec(live)
        .and_then(|spec| spec.resume_remote_id);
    assert_eq!(resumed, Some(format!("remote-{id}")));
    assert_eq!(stage.state(live)?, AgentRunState::Connecting);
    stage.say(connected(live))?;
    assert_eq!(stage.state(live)?, AgentRunState::Idle);
    Ok(())
}

#[test]
fn an_agent_that_does_not_start_leaves_no_chat() -> TestResult {
    let stage = Stage::new()?;
    stage.agents.refuse_next("no such file");
    assert!(stage.start(ProviderId::Claude, Some("hello")).is_err());
    assert!(stage.only_chat().is_err());
    assert_eq!(stage.agents.started(), [] as [u64; 0]);
    Ok(())
}
