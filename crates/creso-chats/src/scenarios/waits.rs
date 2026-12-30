//! Chats that wait: for a usage limit, a planned time, a background task, or a wake-up.

use std::time::{Duration, SystemTime};

use creso_agents::hub::SessionCommand;
use creso_agents::{
    AgentEvent, AgentRunState, AutonomousTurnCause, BackgroundTask, BackgroundTaskState,
    ProviderId, ScheduledWakeup, UsageSnapshot, UsageWindow, WakeupChange,
};
use creso_chats_client::protocol::LimitLift;

use super::{AgentRegistry, Stage, TestResult, finished, prompts, text};

const MINUTE: Duration = Duration::from_secs(60);

impl Stage {
    fn connected(&self, id: u64) -> Result<bool, Box<dyn std::error::Error>> {
        self.chat(id, |chat| chat.hub_connected)
    }
}

fn task(local_id: u64, state: BackgroundTaskState) -> AgentEvent {
    AgentEvent::BackgroundTaskUpdated {
        local_id,
        task: BackgroundTask {
            id: "task".into(),
            name: "make".into(),
            kind: BackgroundTask::SHELL_KIND.into(),
            description: "make".into(),
            can_stop: true,
            state,
            output_file: None,
        },
    }
}

#[test]
fn a_finished_chat_closes_its_agent_after_a_moment() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Claude)?;
    stage.pass(Duration::from_secs(5));
    assert!(stage.connected(id)?);
    stage.pass(Duration::from_secs(2));
    assert!(!stage.connected(id)?);
    assert!(matches!(
        stage.agents.commands(id).as_slice(),
        [SessionCommand::Close]
    ));
    assert_eq!(stage.state(id)?, AgentRunState::Idle);
    Ok(())
}

#[test]
fn a_usage_limit_with_a_known_end_continues_the_chat() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    stage.enqueue(id, "two")?;
    let reset = stage.wall_time().duration_since(SystemTime::UNIX_EPOCH)? + 30 * MINUTE;
    stage.say(AgentEvent::UsageUpdated {
        local_id: id,
        usage: UsageSnapshot {
            quota_windows: vec![UsageWindow {
                label: "5h Window".into(),
                used_percent: 100.0,
                reset_at: Some(reset.as_secs().to_string()),
            }],
            ..UsageSnapshot::default()
        },
    })?;
    stage.say(AgentEvent::Error {
        local_id: id,
        message: "You've hit your usage limit".into(),
    })?;
    assert!(stage.chat(id, |chat| chat.usage_limit_continue.is_some())?);
    stage.say(finished(id))?;
    assert_eq!(prompts(&stage.agents.commands(id)), [] as [&str; 0]);

    // The end of the limit has come.
    let now = stage.wall_time();
    stage.edit(id, |chat| {
        if let Some(waiting) = chat.usage_limit_continue.as_mut() {
            waiting.send_at = now;
        }
    })?;
    stage.pass(MINUTE);
    assert_eq!(prompts(&stage.agents.commands(id)), ["continue"]);
    assert_eq!(stage.queued(id)?, ["two"]);
    Ok(())
}

/// Codex refuses the turn before it reports the window as full.
#[test]
fn a_limit_without_a_time_waits_for_the_nearly_full_window() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Codex, "one")?;
    let reset = stage.wall_time().duration_since(SystemTime::UNIX_EPOCH)? + 30 * MINUTE;
    let nearly_full = UsageWindow {
        label: "5h Window".into(),
        used_percent: 98.0,
        reset_at: Some(reset.as_secs().to_string()),
    };
    stage.edit(id, |chat| chat.usage.quota_windows = vec![nearly_full])?;
    stage.say(AgentEvent::Error {
        local_id: id,
        message: "Your workspace is out of credits.".into(),
    })?;
    // The check for a limit lifted early would call 98 % lifted.
    assert!(stage.chat(id, |chat| {
        let waiting = chat.usage_limit_continue.as_ref();
        waiting.is_some_and(|waiting| !LimitLift::Early.releases(waiting.source))
    })?);
    Ok(())
}

#[test]
fn stopping_a_chat_that_waits_for_a_limit_ends_the_wait() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    let reset = stage.wall_time().duration_since(SystemTime::UNIX_EPOCH)? + 30 * MINUTE;
    let used_up = UsageWindow {
        label: "5h Window".into(),
        used_percent: 100.0,
        reset_at: Some(reset.as_secs().to_string()),
    };
    stage.edit(id, |chat| chat.usage.quota_windows = vec![used_up])?;
    stage.say(AgentEvent::Error {
        local_id: id,
        message: "You've hit your usage limit".into(),
    })?;
    assert!(stage.chat(id, |chat| chat.usage_limit_continue.is_some())?);
    stage.run(|cx| AgentRegistry::cancel_turn(&stage.project, id, cx))?;
    assert!(stage.chat(id, |chat| chat.usage_limit_continue.is_none())?);
    assert!(stage.agents.commands(id).is_empty());
    Ok(())
}

#[test]
fn a_planned_message_goes_out_at_its_time() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Claude)?;
    let (now, later) = (stage.wall_time(), stage.wall_time() + 60 * MINUTE);
    stage.edit(id, |chat| {
        let planned = &mut chat.scheduled_prompts;
        planned.enqueue("now".into(), Vec::new(), now);
        planned.enqueue("later".into(), Vec::new(), later);
    })?;
    stage.run(AgentRegistry::ensure_timer_running);
    assert_eq!(prompts(&stage.agents.commands(id)), [] as [&str; 0]);
    stage.pass(Duration::from_secs(1));
    assert_eq!(prompts(&stage.agents.commands(id)), ["now"]);
    let waiting = stage.chat(id, |chat| {
        let planned = chat.scheduled_prompts.iter();
        planned.map(|item| item.text.clone()).collect::<Vec<_>>()
    })?;
    assert_eq!(waiting, ["later"]);
    Ok(())
}

#[test]
fn a_planned_message_starts_a_closed_agent_again() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Claude)?;
    stage.pass(Duration::from_secs(7));
    assert!(!stage.connected(id)?);
    let later = stage.wall_time() + 60 * MINUTE;
    let mut planned = 0;
    stage.edit(id, |chat| {
        planned = chat
            .scheduled_prompts
            .enqueue("later".into(), Vec::new(), later);
    })?;
    assert!(
        stage.run(|cx| {
            AgentRegistry::send_scheduled_prompt_now(&stage.project, id, planned, cx)
        })
    );
    let live = stage.only_chat()?;
    assert_ne!(live, id);
    stage.say(super::connected(live))?;
    assert_eq!(prompts(&stage.agents.commands(live)), ["later"]);
    Ok(())
}

#[test]
fn a_background_task_keeps_the_agent_until_it_ends() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "build")?;
    stage.say(task(id, BackgroundTaskState::Running))?;
    stage.say(finished(id))?;
    stage.pass(MINUTE);
    assert!(stage.connected(id)?);

    stage.run(|cx| {
        AgentRegistry::stop_background_task(&stage.project, id, "task".into(), cx);
    });
    assert!(matches!(stage.agents.commands(id).as_slice(),
        [SessionCommand::StopBackgroundTask { task_id }] if task_id == "task"));
    stage.say(task(id, BackgroundTaskState::Stopped))?;
    stage.pass(MINUTE);
    assert!(!stage.connected(id)?);
    Ok(())
}

#[test]
fn an_agent_that_wakes_up_starts_its_own_turn() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "check later")?;
    let wakeup = ScheduledWakeup {
        at: stage.wall_time() + 10 * MINUTE,
        reason: "check".into(),
    };
    stage.say(AgentEvent::WakeupChanged {
        local_id: id,
        change: WakeupChange::Scheduled(wakeup),
    })?;
    stage.say(finished(id))?;
    stage.pass(MINUTE);
    assert!(stage.connected(id)?);

    stage.say(AgentEvent::AutonomousTurnStarted {
        local_id: id,
        cause: AutonomousTurnCause::ScheduledWakeup,
    })?;
    assert_eq!(stage.state(id)?, AgentRunState::Working);
    stage.say(text(id, "all green"))?;
    stage.say(finished(id))?;
    assert_eq!(
        stage.texts(id)?.last().map(String::as_str),
        Some("all green")
    );
    Ok(())
}

#[test]
fn a_cancelled_wakeup_closes_the_agent_and_is_mentioned_later() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "check later")?;
    let wakeup = ScheduledWakeup {
        at: stage.wall_time() + 10 * MINUTE,
        reason: "check".into(),
    };
    stage.say(AgentEvent::WakeupChanged {
        local_id: id,
        change: WakeupChange::Scheduled(wakeup),
    })?;
    stage.say(finished(id))?;
    stage.run(|cx| AgentRegistry::cancel_wakeup(&stage.project, id, cx));
    assert!(!stage.connected(id)?);

    let live = stage.run(|cx| AgentRegistry::ensure_session_connected(&stage.project, id, cx));
    stage.enqueue(live, "next")?;
    stage.say(super::connected(live))?;
    let commands = stage.agents.commands(live);
    let sent = prompts(&commands);
    assert!(
        matches!(sent.as_slice(), [prompt] if prompt.contains("next") && *prompt != "next"),
        "{sent:?}"
    );
    assert_eq!(stage.texts(live)?.last().map(String::as_str), Some("next"));
    Ok(())
}
