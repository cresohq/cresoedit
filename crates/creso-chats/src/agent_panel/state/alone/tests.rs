use std::path::PathBuf;

use creso_agents::{
    ApprovalMode, ConfigOption, ConfigOptionChoice, PermissionOption, PermissionOptionKind,
    SteerOutcome,
};

use super::*;

fn chat() -> AgentSessionState {
    AgentSessionState::new(
        1,
        "chat".into(),
        PathBuf::from("/project"),
        ProviderId::Claude,
        None,
        None,
        "New chat".into(),
    )
}

fn option(id: &str, category: &str, current: &str, values: &[&str]) -> ConfigOption {
    ConfigOption {
        id: id.into(),
        category: Some(category.into()),
        label: id.into(),
        current_value: current.into(),
        choices: (values.iter())
            .map(|value| ConfigOptionChoice {
                value: (*value).into(),
                label: (*value).into(),
            })
            .collect(),
    }
}

fn request(kinds: &[PermissionOptionKind]) -> PermissionRequest {
    PermissionRequest {
        request_id: "ask".into(),
        title: "Run a command".into(),
        detail: String::new(),
        tool_name: None,
        command: Some("make".into()),
        file_path: None,
        crosses_sandbox_boundary: false,
        mcp_server: None,
        options: (kinds.iter().enumerate())
            .map(|(index, kind)| PermissionOption {
                option_id: index.to_string(),
                label: String::new(),
                kind: *kind,
            })
            .collect(),
    }
}

#[test]
fn plan_mode_and_effort_are_set_once_the_agent_offers_them() {
    let mut chat = chat();
    chat.start_alone(
        OwnStart {
            approval: Some(ApprovalMode::Ask),
            plan: true,
            effort: Some("HIGH".into()),
            ..OwnStart::default()
        },
        Vec::new(),
    );
    chat.config_options = std::sync::Arc::new(vec![
        option("effort", "thought_level", "low", &["low", "high"]),
        option("mode", "mode", "default", &["default", "plan"]),
    ]);
    let wanted = [("effort", "high"), ("mode", "plan")];
    let wanted = wanted.map(|(id, value)| (id.to_owned(), value.to_owned()));
    assert_eq!(chat.take_on_connect(), wanted);
    assert!(chat.take_on_connect().is_empty(), "only once");

    // A chat with its own mode stays in plan mode although its CLI ends between the turns.
    let options = std::sync::Arc::make_mut(&mut chat.config_options);
    for (option, (_, value)) in options.iter_mut().zip(&wanted) {
        option.current_value.clone_from(value);
    }
    chat.mark_parked();
    for option in std::sync::Arc::make_mut(&mut chat.config_options) {
        option.current_value = "default".into();
    }
    let [_, mode] = wanted;
    assert_eq!(chat.take_on_connect(), [mode]);
}

#[test]
fn only_the_message_that_says_so_allows_everything() {
    use PermissionOptionKind::{AllowAlways, AllowOnce, RejectOnce};
    let mut chat = chat();
    let plain = chat.prompt_queue.enqueue("one".into(), Vec::new());
    let unasked = chat.prompt_queue.enqueue("two".into(), Vec::new());
    chat.mark_unasked(unasked, true);

    chat.next_is_queued(plain);
    chat.begin_asking();
    let once = request(&[RejectOnce, AllowOnce, AllowAlways]);
    assert_eq!(chat.allow_unasked(&once), None);

    chat.next_is_queued(unasked);
    chat.begin_asking();
    assert_eq!(chat.allow_unasked(&once).as_deref(), Some("1"));
    let shown = chat.unasked.clone().unwrap_or_default();
    assert_eq!(
        shown.since(0).collect::<Vec<_>>(),
        ["Run a command — cmd: make"]
    );
    // Never for good, and never when it is unclear which answer is meant.
    for unclear in [request(&[AllowAlways]), request(&[AllowOnce, AllowOnce])] {
        assert_eq!(chat.allow_unasked(&unclear), None);
    }

    // What the program itself sends goes on with the message; the next message starts anew.
    chat.next_asks = Asks::AsBefore;
    chat.begin_asking();
    assert!(chat.unasked.is_some());
    chat.begin_asking();
    assert!(chat.unasked.is_none());
}

#[test]
fn plans_still_ask_and_approvals_show_when_they_cross_the_sandbox_boundary() {
    use PermissionOptionKind::{AllowOnce, RejectOnce};
    let mut chat = chat();
    chat.unasked = Some(Unasked::default());
    for id in ["exit-plan-mode", "restore_previous"] {
        let mut plan = request(&[RejectOnce, AllowOnce]);
        if let Some(reject) = plan.options.first_mut() {
            reject.option_id = id.into();
        }
        assert_eq!(chat.allow_unasked(&plan), None, "{id}");
    }
    let mut tool = request(&[AllowOnce]);
    tool.crosses_sandbox_boundary = true;
    assert_eq!(chat.allow_unasked(&tool).as_deref(), Some("0"));
    let shown = chat.unasked.take().unwrap_or_default();
    assert_eq!(
        shown.since(0).collect::<Vec<_>>(),
        ["Run a command — cmd: make [crosses sandbox boundary]"]
    );
}

#[test]
fn a_message_that_asks_ends_it_for_the_running_turn() {
    for (unasked, stays) in [(true, true), (false, false)] {
        let mut chat = chat();
        chat.unasked = Some(Unasked::default());
        let id = chat.prompt_queue.enqueue("steer".into(), Vec::new());
        chat.mark_unasked(id, unasked);
        let prompt = chat.prompt_queue.remove(id);
        chat.pending_steers.extend(prompt);
        chat.finish_steer(id, SteerOutcome::Injected);
        assert_eq!(chat.unasked.is_some(), stays);
    }
}

#[test]
fn nothing_is_allowed_after_the_agent_ended_or_the_program_started_again() {
    let mut chat = chat();
    chat.unasked = Some(Unasked::default());
    let id = chat.prompt_queue.enqueue("later".into(), Vec::new());
    chat.mark_unasked(id, true);
    chat.approval = Some(ApprovalMode::Auto);
    chat.mark_parked();
    assert!(chat.unasked.is_none());

    let stored = chat.to_stored_chat(false);
    let loaded = AgentSessionState::from_stored(2, stored, false);
    assert!(loaded.unasked_prompts.is_empty());
    assert_eq!(loaded.approval, Some(ApprovalMode::Auto));
}

#[test]
fn the_environment_of_a_run_is_not_replaced() {
    let pair = |value: &str| vec![(String::from("KEY"), value.to_owned())];
    let mut run = chat();
    run.run_env = pair("run");
    run.use_terminal_environment(pair("terminal"));
    assert_eq!(run.run_env, pair("run"));

    let mut chat = chat();
    chat.use_terminal_environment(pair("one"));
    chat.use_terminal_environment(pair("two"));
    assert_eq!(chat.run_env, pair("two"));
}
