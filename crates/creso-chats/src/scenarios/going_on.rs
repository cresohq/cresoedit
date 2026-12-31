//! Going on without an editor, and with a new version of the program.

use std::time::{Duration, SystemTime};

use creso_agents::{
    AgentEvent, AgentRunState, PendingUsageLimitContinue, PermissionRequest, ProviderId,
    ResetTimeSource,
};
use creso_chats::agent_registry::WorkKind;
use creso_remote::{PromptMentions, RemoteCommand};

use super::{Registry, Stage, TestResult, finished, prompts, text};

const HOUR: Duration = Duration::from_hours(1);

fn question(local_id: u64) -> AgentEvent {
    AgentEvent::PermissionRequested {
        local_id,
        request: PermissionRequest {
            request_id: "question".into(),
            title: "Run it".into(),
            detail: String::new(),
            tool_name: None,
            command: None,
            file_path: None,
            crosses_sandbox_boundary: false,
            mcp_server: None,
            options: Vec::new(),
        },
    }
}

impl Stage {
    fn change_waits(&self, waits: bool) {
        self.run(|cx| Registry::set_change_waits(waits, cx));
        self.settle();
    }

    fn work(&self) -> Vec<WorkKind> {
        let now = self.wall_time();
        let working = self.registry(|registry| registry.working_chats(now));
        working.into_values().map(|(kind, _)| kind).collect()
    }
}

#[test]
fn a_long_queue_lets_a_new_version_take_over_between_two_messages() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    stage.enqueue(id, "two")?;
    stage.enqueue(id, "three")?;
    stage.change_waits(true);
    stage.say(text(id, "done"))?;
    stage.say(finished(id))?;
    assert_eq!(prompts(&stage.agents.commands(id)), [] as [&str; 0]);
    assert_eq!(stage.work(), [], "it can take over now");
    assert!(!stage.registry(Registry::waiting).is_empty());

    // The next one sends the rest, each message once.
    let waiting = stage.registry(Registry::waiting);
    let stage = stage.restart();
    stage.run(|cx| Registry::resume_waiting(waiting, cx));
    stage.settle();
    let id = stage.only_chat()?;
    stage.say(super::connected(id))?;
    assert_eq!(prompts(&stage.agents.commands(id)), ["two"]);
    assert_eq!(stage.queued(id)?, ["three"]);
    Ok(())
}

/// The new version may take long to start. The project was dropped from memory meanwhile, so the
/// manager ended without another one, and nobody sent the message.
#[test]
fn a_planned_message_due_during_the_change_is_sent_by_the_new_version() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Claude)?;
    let due = stage.wall_time() + Duration::from_secs(5);
    stage.edit(id, |chat| {
        let planned = &mut chat.scheduled_prompts;
        planned.enqueue("planned".into(), Vec::new(), due);
    })?;
    stage.run(Registry::ensure_timer_running);
    stage.close_window();
    stage.change_waits(true);
    stage.pass(Duration::from_secs(20));
    assert_eq!(prompts(&stage.agents.commands(id)), [] as [&str; 0]);
    let waiting = stage.registry(Registry::waiting);
    assert!(!waiting.is_empty(), "a reason to go on");

    let stage = stage.restart();
    stage.run(|cx| Registry::resume_waiting(waiting, cx));
    stage.settle();
    let id = stage.only_chat()?;
    stage.say(super::connected(id))?;
    assert_eq!(prompts(&stage.agents.commands(id)), ["planned"]);
    Ok(())
}

/// The user has to look at the error first. The manager would run forever for the message.
#[test]
fn a_queue_that_stopped_with_an_error_is_no_reason_to_go_on() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    stage.enqueue(id, "two")?;
    stage.say(AgentEvent::Error {
        local_id: id,
        message: "no network".into(),
    })?;
    assert_eq!(stage.queued(id)?, ["two"]);
    stage.close_window();
    stage.pass(Duration::from_secs(60));
    assert!(stage.registry(Registry::waiting).is_empty());
    Ok(())
}

#[test]
fn the_queue_goes_on_when_the_new_version_does_not_come() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    stage.enqueue(id, "two")?;
    stage.change_waits(true);
    stage.say(finished(id))?;
    assert_eq!(prompts(&stage.agents.commands(id)), [] as [&str; 0]);
    stage.change_waits(false);
    assert_eq!(prompts(&stage.agents.commands(id)), ["two"]);
    Ok(())
}

#[test]
fn a_queue_does_not_wait_while_another_chat_works() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    let _other = stage.working(ProviderId::Codex, "long")?;
    stage.enqueue(id, "two")?;
    stage.change_waits(true);
    stage.say(finished(id))?;
    assert_eq!(prompts(&stage.agents.commands(id)), ["two"]);
    Ok(())
}

#[test]
fn a_held_queue_goes_on_when_another_chat_begins_to_work() -> TestResult {
    let stage = Stage::new()?;
    let other = stage.idle(ProviderId::Codex)?;
    let id = stage.working(ProviderId::Claude, "one")?;
    stage.enqueue(id, "two")?;
    stage.change_waits(true);
    stage.say(finished(id))?;
    stage.run(Registry::release_held);
    stage.settle();
    assert_eq!(prompts(&stage.agents.commands(id)), [] as [&str; 0]);
    stage.edit(other, |chat| chat.run_state = AgentRunState::Working)?;
    stage.run(Registry::release_held);
    stage.settle();
    assert_eq!(prompts(&stage.agents.commands(id)), ["two"]);
    Ok(())
}

#[test]
fn a_message_of_a_phone_during_the_change_is_sent_by_the_new_version() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Claude)?;
    let chat = stage.chat(id, |chat| chat.chat_id.clone())?;
    let project = creso_remote::workspace_id_for_path(&stage.project);
    stage.run(Registry::hold_everything);
    let keep = |text: &str| {
        stage.run(|cx| {
            Registry::keep_remote_prompt(
                &project,
                &chat,
                text,
                Vec::new(),
                &PromptMentions::default(),
                cx,
            )
        })
    };
    assert_eq!(keep("from the phone"), Ok(()));
    assert_eq!(prompts(&stage.agents.commands(id)), [] as [&str; 0]);

    let waiting = stage.registry(Registry::waiting);
    let stage = stage.restart();
    stage.run(|cx| Registry::resume_waiting(waiting, cx));
    stage.settle();
    let id = stage.only_chat()?;
    stage.say(super::connected(id))?;
    assert_eq!(prompts(&stage.agents.commands(id)), ["from the phone"]);
    Ok(())
}

#[test]
fn a_message_of_a_phone_waits_until_the_new_version_has_read_the_chats() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    stage.say(finished(id))?;
    let command = RemoteCommand::SendPrompt {
        workspace_id: creso_remote::workspace_id_for_path(&stage.project),
        chat_id: stage.chat(id, |chat| chat.chat_id.clone())?,
        prompt: "from the phone".into(),
        images: Vec::new(),
        mentions: PromptMentions::default(),
        reply: None,
    };
    let stage = stage.restart();
    stage.close_window();
    let project = stage.project.clone();
    stage.run(|cx| {
        Registry::set_pinned_projects(&[project], cx);
        Registry::handle_remote_command(command, cx);
    });
    stage.settle();
    let id = stage.only_chat()?;
    stage.say(super::connected(id))?;
    assert_eq!(prompts(&stage.agents.commands(id)), ["from the phone"]);
    Ok(())
}

#[test]
fn a_message_behind_paused_ones_is_refused_during_the_change() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Claude)?;
    stage.enqueue(id, "paused")?;
    let chat = stage.chat(id, |chat| chat.chat_id.clone())?;
    let project = creso_remote::workspace_id_for_path(&stage.project);
    stage.run(Registry::hold_everything);
    let kept = stage.run(|cx| {
        Registry::keep_remote_prompt(
            &project,
            &chat,
            "late",
            Vec::new(),
            &PromptMentions::default(),
            cx,
        )
    });
    assert!(kept.is_err());
    assert_eq!(stage.queued(id)?, ["paused"]);
    Ok(())
}

#[test]
fn a_planned_message_in_a_paused_chat_keeps_nobody_awake() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Claude)?;
    let now = stage.wall_time();
    stage.edit(id, |chat| {
        chat.queue_paused = true;
        chat.scheduled_prompts
            .enqueue("due".into(), Vec::new(), now);
    })?;
    stage.run(Registry::ensure_timer_running);
    assert!(stage.registry(Registry::waiting).is_empty());
    assert!(!stage.registry(Registry::has_timer));
    stage.run(|cx| Registry::resume_queue(&stage.project, id, cx));
    assert!(stage.registry(Registry::has_timer));
    stage.pass(Duration::from_secs(1));
    assert_eq!(prompts(&stage.agents.commands(id)), ["due"]);
    Ok(())
}

#[test]
fn a_chat_goes_on_waiting_for_its_usage_limit() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Claude)?;
    let until = PendingUsageLimitContinue {
        send_at: stage.wall_time() + HOUR,
        source: ResetTimeSource::MessageText,
    };
    stage.edit(id, |chat| chat.usage_limit_continue = Some(until))?;
    let waiting = stage.registry(Registry::waiting);
    let stage = stage.restart();
    let id = stage.only_chat()?;
    assert!(stage.chat(id, |chat| chat.usage_limit_continue.is_none())?);
    // The project may be open already or not.
    stage.run(|cx| Registry::resume_waiting(waiting.clone(), cx));
    assert_eq!(stage.registry(Registry::waiting), waiting);
    stage.pass(HOUR + Duration::from_mins(1));
    let id = stage.only_chat()?;
    stage.say(super::connected(id))?;
    assert_eq!(prompts(&stage.agents.commands(id)), ["continue"]);
    assert!(stage.registry(Registry::waiting).is_empty());
    Ok(())
}

#[test]
fn a_planned_message_is_sent_without_a_window() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Claude)?;
    let later: SystemTime = stage.wall_time() + HOUR;
    stage.edit(id, |chat| {
        chat.scheduled_prompts
            .enqueue("later".into(), Vec::new(), later);
    })?;
    let waiting = stage.registry(Registry::waiting);
    let stage = stage.restart();
    stage.close_window();
    stage.run(|cx| Registry::resume_waiting(waiting, cx));
    stage.settle();
    assert_eq!(stage.work(), []);
    stage.pass(HOUR + Duration::from_mins(1));
    let id = stage.only_chat()?;
    stage.say(super::connected(id))?;
    assert_eq!(prompts(&stage.agents.commands(id)), ["later"]);
    Ok(())
}

#[test]
fn everything_that_works_can_be_stopped() -> TestResult {
    let stage = Stage::new()?;
    let answers = stage.working(ProviderId::Claude, "one")?;
    let asks = stage.working(ProviderId::Codex, "two")?;
    stage.enqueue(answers, "waits")?;
    stage.say(question(asks))?;
    let mut work = stage.work();
    work.sort_by_key(|kind| kind.name());
    assert_eq!(work, [WorkKind::Answer, WorkKind::Question]);

    // One of the agents does not react.
    stage.run(Registry::stop_all_work);
    stage.say(super::ended(answers, "cancelled"))?;
    assert_eq!(stage.work(), [WorkKind::Question]);
    stage.pass(Duration::from_secs(6));
    assert_eq!(stage.work(), []);
    assert_eq!(stage.state(asks)?, AgentRunState::Idle);
    assert!(stage.chat(asks, |chat| chat.pending_permission.is_none())?);
    assert_eq!(stage.queued(answers)?, ["waits"], "it is paused");
    Ok(())
}
