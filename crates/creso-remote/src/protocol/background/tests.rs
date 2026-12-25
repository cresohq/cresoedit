use std::time::{Duration, SystemTime};

use creso_agents::{
    BackgroundTask, BackgroundTaskState, BackgroundWork, ProviderId, ScheduledWakeup,
    UsageSnapshot, WakeupChange,
};

use super::{BackgroundTaskDto, BackgroundTaskStateDto, BackgroundWakeupDto};
use crate::protocol::{ChatDetailDto, ChatSummaryDto, RemoteRunState};

fn task(id: &str, can_stop: bool, state: BackgroundTaskState) -> BackgroundTask {
    BackgroundTask {
        id: id.to_owned(),
        name: String::from("cargo test"),
        kind: String::from("shell"),
        description: String::from("cargo test --workspace"),
        can_stop,
        state,
        output_file: None,
    }
}

fn at(secs: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
}

fn chat(
    background_tasks: Vec<BackgroundTaskDto>,
    wakeup: Option<BackgroundWakeupDto>,
) -> ChatDetailDto {
    ChatDetailDto {
        summary: ChatSummaryDto {
            chat_id: String::from("chat-1"),
            workspace_id: String::from("ws-1"),
            provider: ProviderId::Claude,
            provider_label: String::from("Claude Code"),
            profile_label: String::new(),
            title: String::from("Build"),
            marked: false,
            selected_model: None,
            run_state: RemoteRunState::Idle,
            has_pending_permission: false,
            has_pending_plan: false,
            archived: false,
            message_count: 0,
            updated_at_secs: 0,
            last_error: None,
            background_task_count: background_tasks.len(),
            background_wakeup: wakeup,
            usage_limit_continue_at_secs: None,
        },
        messages: Vec::new(),
        models: Vec::new(),
        config_options: Vec::new(),
        pending_permission: None,
        pending_plan: None,
        queued_prompts: Vec::new(),
        queue_items: Vec::new(),
        scheduled_items: Vec::new(),
        connecting_prompt_id: None,
        offers_steering: false,
        can_steer: false,
        background_tasks,
        supports_images: None,
        approval_mode: None,
        switch: None,
        usage: UsageSnapshot::default(),
        usage_limits: Vec::new(),
    }
}

#[test]
fn maps_running_tasks_with_the_desktop_label() {
    let mut work = BackgroundWork::default();
    work.apply_task(task("t1", true, BackgroundTaskState::Running));
    work.apply_task(task("t2", false, BackgroundTaskState::Paused));

    let tasks = BackgroundTaskDto::from_work(&work);
    assert_eq!(
        tasks,
        vec![
            BackgroundTaskDto {
                id: String::from("t1"),
                name: String::from("cargo test"),
                kind: String::from("shell"),
                description: String::from("cargo test --workspace"),
                label: String::from("Shell · cargo test"),
                can_stop: true,
                state: BackgroundTaskStateDto::Running,
            },
            BackgroundTaskDto {
                id: String::from("t2"),
                name: String::from("cargo test"),
                kind: String::from("shell"),
                description: String::from("cargo test --workspace"),
                label: String::from("Shell · cargo test"),
                can_stop: false,
                state: BackgroundTaskStateDto::Paused,
            },
        ]
    );
    assert_eq!(
        BackgroundTaskDto::from_task(&task("t3", true, BackgroundTaskState::Completed)),
        None
    );
}

#[test]
fn maps_only_a_pending_wakeup() {
    let mut work = BackgroundWork::default();
    assert_eq!(BackgroundWakeupDto::from_work(&work, at(1_000)), None);

    work.apply_wakeup(WakeupChange::Scheduled(ScheduledWakeup {
        at: at(1_300),
        reason: String::from(" check CI "),
    }));
    assert_eq!(
        BackgroundWakeupDto::from_work(&work, at(1_000)),
        Some(BackgroundWakeupDto {
            at_secs: 1_300,
            reason: String::from("check CI"),
        })
    );
    // Long past its time without firing: no longer pending, like the desktop strip.
    assert_eq!(BackgroundWakeupDto::from_work(&work, at(100_000)), None);
}

#[test]
fn chat_without_background_work_serializes_like_before() -> Result<(), serde_json::Error> {
    let json = serde_json::to_value(chat(Vec::new(), None))?;
    assert!(json.get("background_tasks").is_none());
    let summary = json.get("summary");
    assert!(
        summary
            .and_then(|s| s.get("background_task_count"))
            .is_none()
    );
    assert!(summary.and_then(|s| s.get("background_wakeup")).is_none());
    Ok(())
}

#[test]
fn old_payload_without_background_fields_still_parses() -> Result<(), Box<dyn std::error::Error>> {
    let mut work = BackgroundWork::default();
    work.apply_task(task("t1", true, BackgroundTaskState::Running));
    let wakeup = Some(BackgroundWakeupDto {
        at_secs: 1_300,
        reason: String::new(),
    });
    let full = chat(BackgroundTaskDto::from_work(&work), wakeup);
    let mut json = serde_json::to_value(&full)?;
    assert_eq!(serde_json::from_value::<ChatDetailDto>(json.clone())?, full);

    let detail = json.as_object_mut().ok_or("detail is not an object")?;
    detail.remove("background_tasks");
    let summary = detail
        .get_mut("summary")
        .and_then(serde_json::Value::as_object_mut)
        .ok_or("summary is not an object")?;
    summary.remove("background_task_count");
    summary.remove("background_wakeup");

    let old: ChatDetailDto = serde_json::from_value(json)?;
    assert_eq!(old, chat(Vec::new(), None));
    Ok(())
}
