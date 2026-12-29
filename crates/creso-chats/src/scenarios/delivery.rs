//! A message counts as sent only once it is saved, and is never sent twice by itself.

use std::fs;

use creso_agents::{AgentRunState, ChatMessageRole, ProviderId};
use creso_chats_client::store::StoreProblem;
use creso_chats_client::words::{ChatError, ChatText};

use super::{AgentRegistry, Stage, TestResult, connected, finished, prompts, saved_chats, text};

/// Makes saving fail like a full disk: a file is where the folder of the chats belongs.
pub(super) fn block_saving(stage: &Stage) -> TestResult {
    let projects = stage.store_dir().join("projects");
    fs::rename(&projects, stage.store_dir().join("away"))?;
    Ok(fs::write(projects, "")?)
}

pub(super) fn allow_saving(stage: &Stage) -> TestResult {
    let projects = stage.store_dir().join("projects");
    fs::remove_file(&projects)?;
    Ok(fs::rename(stage.store_dir().join("away"), projects)?)
}

#[test]
fn a_message_that_cannot_be_saved_is_not_sent_and_waits_in_the_queue() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Claude)?;
    drop(stage.agents.commands(id));
    block_saving(&stage)?;
    stage.run(|cx| AgentRegistry::dispatch_prompt_now(&stage.project, id, "again", &[], cx));
    stage.settle();
    assert_eq!(prompts(&stage.agents.commands(id)), [] as [&str; 0]);
    assert_eq!(stage.texts(id)?, ["first", "done"]);
    assert_eq!(stage.queued(id)?, ["again"]);
    assert_eq!(stage.state(id)?, AgentRunState::Error);
    let error = stage.chat(id, |chat| chat.last_error.clone())?;
    assert!(matches!(error, Some(ChatError::NotSaved(_))), "{error:?}");
    let problems = || {
        stage.registry(|registry| {
            let project = registry.workspace(&stage.project);
            project.map(|project| project.saved.problems().to_vec())
        })
    };
    let shown = problems().unwrap_or_default();
    assert!(matches!(shown.as_slice(), [StoreProblem::NotSaved { .. }]));

    allow_saving(&stage)?;
    stage.pass(std::time::Duration::from_secs(31));
    assert_eq!(problems(), Some(Vec::new()), "it is tried again by itself");
    let saved = saved_chats(&stage).chats;
    assert_eq!(saved.first().map(|chat| chat.queue.prompts.len()), Some(1));
    stage.run(|cx| AgentRegistry::dispatch_next_queued_prompt(&stage.project, id, cx));
    stage.settle();
    assert_eq!(prompts(&stage.agents.commands(id)), ["again"]);
    assert_eq!(stage.texts(id)?, ["first", "done", "again"]);
    Ok(())
}

#[test]
fn a_message_is_noted_as_being_sent_until_the_agent_reacts() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    let saved = saved_chats(&stage);
    let message = stage.chat(id, |chat| chat.messages.first().map(|m| m.id))?;
    assert_eq!(Some(saved.being_sent), message.map(|id| vec![id]));
    stage.say(text(id, "yes"))?;
    assert_eq!(saved_chats(&stage).being_sent, [] as [u64; 0]);
    Ok(())
}

#[test]
fn after_a_crash_the_user_decides_about_a_message_that_may_not_have_arrived() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    stage.enqueue(id, "two")?;
    stage.run(|cx| AgentRegistry::persist_live_session(&stage.project, id, cx));
    stage.settle();

    let mut stage = stage.crash();
    for again in [false, true] {
        let id = stage.only_chat()?;
        assert!(
            stage.agents.started().is_empty(),
            "nothing is sent by itself"
        );
        assert_eq!(stage.texts(id)?, ["one"]);
        let message = stage.chat(id, |chat| chat.being_sent.first().copied())?;
        let message = message.ok_or("nobody is asked")?;
        if !again {
            // Not decided yet: the question stays.
            stage = stage.crash();
            continue;
        }
        stage.run(|cx| AgentRegistry::settle_sent(&stage.project, id, message, true, cx));
        stage.settle();
        let live = stage.only_chat()?;
        stage.say(connected(live))?;
        assert_eq!(prompts(&stage.agents.commands(live)), ["one"]);
        assert_eq!(stage.texts(live)?, ["one"], "it is in the chat once");
        stage.say(text(live, "yes"))?;
        stage.say(finished(live))?;
        assert_eq!(prompts(&stage.agents.commands(live)), ["two"]);
    }
    Ok(())
}

#[test]
fn a_message_that_arrived_stays_and_is_not_asked_about_again() -> TestResult {
    let stage = Stage::new()?;
    stage.working(ProviderId::Claude, "one")?;
    let stage = stage.crash();
    let id = stage.only_chat()?;
    let message = stage.chat(id, |chat| chat.being_sent.first().copied())?;
    let message = message.ok_or("nobody is asked")?;
    stage.run(|cx| AgentRegistry::settle_sent(&stage.project, id, message, false, cx));
    stage.settle();
    let stage = stage.crash();
    let id = stage.only_chat()?;
    assert_eq!(stage.texts(id)?, ["one"]);
    assert!(stage.chat(id, |chat| chat.being_sent.is_empty())?);
    Ok(())
}

#[test]
fn an_answer_that_a_crash_interrupted_is_marked_once() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    stage.say(text(id, "half"))?;
    let mut stage = stage.crash();
    let notice = ChatText::AnswerInterrupted.text();
    for _ in 0..2 {
        let id = stage.only_chat()?;
        assert_eq!(stage.texts(id)?, ["one", "half", notice.as_str()]);
        let last = stage.transcript(id)?.pop();
        assert!(last.is_some_and(|(role, _)| role == ChatMessageRole::System));
        assert_eq!(stage.state(id)?, AgentRunState::Idle);
        stage = stage.crash();
    }
    Ok(())
}

#[test]
fn a_paused_queue_waits_for_the_user_and_goes_on_with_one_click() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Claude)?;
    drop(stage.agents.commands(id));
    stage.enqueue(id, "two")?;
    let planned = stage.wall_time();
    stage.edit(id, |chat| {
        chat.queue_paused = true;
        chat.scheduled_prompts
            .enqueue("planned".into(), Vec::new(), planned);
    })?;
    stage.run(|cx| AgentRegistry::dispatch_next_queued_prompt(&stage.project, id, cx));
    stage.pass(std::time::Duration::from_secs(60));
    let id = stage.only_chat()?;
    assert_eq!(prompts(&stage.agents.commands(id)), [] as [&str; 0]);

    stage.run(|cx| AgentRegistry::resume_queue(&stage.project, id, cx));
    stage.settle();
    let live = stage.only_chat()?;
    if stage.state(live)? == AgentRunState::Connecting {
        stage.say(connected(live))?;
    }
    assert_eq!(prompts(&stage.agents.commands(live)), ["two"]);
    assert!(!stage.chat(live, |chat| chat.queue_paused)?);
    Ok(())
}

/// Nobody knows whether the agent took it, so it does not go out again by itself.
#[test]
fn a_message_on_its_way_into_the_running_turn_waits_for_the_user_after_a_crash() -> TestResult {
    for in_order in [false, true] {
        let stage = Stage::new()?;
        let id = stage.working(ProviderId::Claude, "one")?;
        stage.say(text(id, "yes"))?;
        let prompt = stage.enqueue(id, "also this")?;
        stage.enqueue(id, "later")?;
        drop(stage.agents.commands(id));
        stage.run(|cx| AgentRegistry::steer_queued_prompt(&stage.project, id, prompt, cx));
        assert!(stage.agents.commands(id).is_empty(), "saved first");
        stage.settle();
        assert_eq!(stage.agents.commands(id).len(), 1);

        let stage = if in_order {
            stage.restart()
        } else {
            stage.crash()
        };
        let id = stage.only_chat()?;
        assert!(stage.agents.started().is_empty(), "in order: {in_order}");
        let queued = stage.queued(id)?;
        assert_eq!(queued, ["also this", "later"], "in order: {in_order}");
    }
    Ok(())
}

#[test]
fn a_message_that_cannot_be_saved_does_not_go_into_the_running_turn() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    stage.say(text(id, "yes"))?;
    let prompt = stage.enqueue(id, "also this")?;
    drop(stage.agents.commands(id));
    block_saving(&stage)?;
    stage.run(|cx| AgentRegistry::steer_queued_prompt(&stage.project, id, prompt, cx));
    stage.settle();
    assert!(stage.agents.commands(id).is_empty());
    assert_eq!(stage.queued(id)?, ["also this"]);
    allow_saving(&stage)
}
