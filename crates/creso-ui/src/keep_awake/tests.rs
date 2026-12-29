use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use creso_agents::{AgentRunState, ProviderId, ScheduledWakeup, WAKEUP_GRACE, WakeupChange};
use creso_core::keep_awake::KeepAwakeMode;
use creso_kit::{App, TestAppContext};
use creso_ui_agents::editor::AppChats as _;

use super::KeepAwake;
use crate::agent_registry::AgentRegistry;
use creso_ui_agents::agent_panel::state::AgentSessionState;

fn start(mode: KeepAwakeMode, cx: &TestAppContext) {
    cx.update(|cx| {
        AgentRegistry::init(&[], &mut cx.chats());
        KeepAwake::init(mode, cx);
    });
}

fn awake(cx: &TestAppContext) -> bool {
    cx.update(|cx| cx.global::<KeepAwake>().blocker.is_some())
}

fn follows_work(cx: &TestAppContext) -> bool {
    cx.update(|cx| cx.global::<KeepAwake>().work.is_some())
}

/// Replaces the only chat of a project without a window.
fn set_chat(cx: &mut App, edit: impl FnOnce(&mut AgentSessionState)) {
    let cwd = PathBuf::from("/nonexistent/creso-keep-awake");
    let mut chat = AgentSessionState::new(
        1,
        String::from("codex-1"),
        cwd.clone(),
        ProviderId::Codex,
        None,
        None,
        String::from("#1"),
    );
    chat.run_state = AgentRunState::Idle;
    edit(&mut chat);
    cx.update_chat_state::<AgentRegistry, _>(|registry, _| {
        registry.ensure_workspace_mut(&cwd, false).sessions = vec![chat];
    });
}

#[creso_kit::test]
fn a_turn_keeps_the_computer_awake_until_it_ends(cx: &TestAppContext) {
    start(KeepAwakeMode::Agents, cx);
    assert!(!awake(cx));
    cx.update(|cx| set_chat(cx, |chat| chat.run_state = AgentRunState::Working));
    assert!(awake(cx));
    cx.update(|cx| set_chat(cx, |_| {}));
    assert!(!awake(cx));
}

#[creso_kit::test]
fn turning_the_setting_off_applies_at_once_and_follows_nothing(cx: &TestAppContext) {
    start(KeepAwakeMode::Agents, cx);
    cx.update(|cx| set_chat(cx, |chat| chat.run_state = AgentRunState::Working));
    assert!(awake(cx));
    cx.update(|cx| KeepAwake::apply_setting(KeepAwakeMode::Off, cx));
    assert!(!awake(cx));
    assert!(!follows_work(cx));
    cx.update(|cx| KeepAwake::apply_setting(KeepAwakeMode::Agents, cx));
    assert!(awake(cx), "the turn still runs");
}

#[creso_kit::test]
fn the_serving_companion_is_a_reason_of_its_own(cx: &TestAppContext) {
    start(KeepAwakeMode::AgentsAndRemote, cx);
    assert!(!awake(cx) && follows_work(cx));
    cx.update(|cx| KeepAwake::set_companion_serving(true, cx));
    assert!(awake(cx) && !follows_work(cx));
    cx.update(|cx| KeepAwake::apply_setting(KeepAwakeMode::Agents, cx));
    assert!(!awake(cx));
    cx.update(|cx| KeepAwake::apply_setting(KeepAwakeMode::AgentsAndRemote, cx));
    assert!(awake(cx));
    cx.update(|cx| KeepAwake::set_companion_serving(false, cx));
    assert!(!awake(cx));
}

#[creso_kit::test]
fn a_missed_wakeup_stops_counting_without_an_event(cx: &TestAppContext) {
    start(KeepAwakeMode::Agents, cx);
    // The wake-up is overdue: it counts for one more second of real time.
    let at = SystemTime::now() + Duration::from_secs(1) - WAKEUP_GRACE;
    cx.update(|cx| {
        set_chat(cx, |chat| {
            chat.background
                .apply_wakeup(WakeupChange::Scheduled(ScheduledWakeup {
                    at,
                    reason: String::from("check CI"),
                }));
        });
    });
    assert!(awake(cx));
    std::thread::sleep(Duration::from_millis(1_100));
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(!awake(cx));
}

#[creso_kit::test]
fn the_pilot_is_followed_once_its_runner_exists(cx: &TestAppContext) {
    start(KeepAwakeMode::Agents, cx);
    cx.update(|cx| {
        let project = PathBuf::from("/nonexistent/creso-keep-awake-pilot");
        crate::pilot::PilotHub::project(&project, cx);
    });
    cx.run_until_parked();
    assert!(follows_work(cx), "the runners are followed anew");
    assert!(!awake(cx));
}
