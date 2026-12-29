use std::path::Path;

use creso_agents::{
    ApprovalMode, ConfigOption, ConfigOptionChoice, ModelInfo, PermissionOption,
    PermissionOptionKind, PermissionRequest, ProviderId,
};

use super::{ChatMode, ChatSettings, Outcome, SettingChange};

fn choices(values: &[&str]) -> Vec<ConfigOptionChoice> {
    values
        .iter()
        .map(|value| ConfigOptionChoice {
            value: (*value).to_owned(),
            label: (*value).to_owned(),
        })
        .collect()
}

fn option(id: &str, category: &str, current: &str, values: &[&str]) -> ConfigOption {
    ConfigOption {
        id: id.to_owned(),
        label: id.to_owned(),
        category: Some(category.to_owned()),
        current_value: current.to_owned(),
        choices: choices(values),
    }
}

fn claude_options(mode: &str, modes: &[&str]) -> Vec<ConfigOption> {
    vec![
        option("model", "model", "opus", &["opus", "haiku"]),
        option("effort", "thought_level", "high", &["low", "high", "max"]),
        option("mode", "mode", mode, modes),
    ]
}

const CLAUDE_MODES: &[&str] = &[
    "default",
    "acceptEdits",
    "plan",
    "auto",
    "bypassPermissions",
];

fn model(id: &str, name: &str, efforts: &[&str], default_effort: Option<&str>) -> ModelInfo {
    ModelInfo {
        id: id.to_owned(),
        display_name: name.to_owned(),
        is_default: false,
        efforts: choices(efforts),
        default_effort: default_effort.map(str::to_owned),
        description: None,
    }
}

fn claude(mode: ChatMode) -> (ChatSettings, Outcome) {
    let mut settings = ChatSettings::new(ProviderId::Claude, mode, None);
    let models = [
        model("opus", "Opus 5.6", &[], None),
        model("haiku", "Haiku 5.5", &[], None),
    ];
    let outcome = settings.connect(&models, &claude_options("default", CLAUDE_MODES));
    (settings, outcome)
}

fn codex(effort: Option<&str>) -> (ChatSettings, Outcome) {
    let mut settings =
        ChatSettings::new(ProviderId::Codex, ChatMode::Ask, effort.map(str::to_owned));
    let models = [
        model(
            "big",
            "Big",
            &["low", "medium", "high", "xhigh"],
            Some("medium"),
        ),
        model("small", "Small", &["low", "medium"], Some("low")),
    ];
    let options = [
        option("model", "model", "big", &["big", "small"]),
        // The hub only knows these three; the model list has the real ones.
        option(
            "reasoning_effort",
            "thought_level",
            "high",
            &["low", "medium", "high"],
        ),
    ];
    let outcome = settings.connect(&models, &options);
    (settings, outcome)
}

fn set(id: &str, value: &str) -> SettingChange {
    super::option_change(id, value)
}

fn command_request(command: &str) -> PermissionRequest {
    let option = |id: &str, kind| PermissionOption {
        option_id: id.to_owned(),
        label: id.to_owned(),
        kind,
    };
    PermissionRequest {
        request_id: String::from("p"),
        title: String::from("Run"),
        detail: String::new(),
        tool_name: Some(String::from("Bash")),
        command: Some(command.to_owned()),
        file_path: None,
        crosses_sandbox_boundary: false,
        mcp_server: None,
        options: vec![
            option("always", PermissionOptionKind::AllowAlways),
            option("once", PermissionOptionKind::AllowOnce),
            option("no", PermissionOptionKind::RejectOnce),
        ],
    }
}

#[test]
fn modes_are_read_in_every_spelling() {
    for (typed, mode) in [
        ("ask", Some(ChatMode::Ask)),
        (" Auto ", Some(ChatMode::Auto)),
        ("PLAN", Some(ChatMode::Plan)),
        ("full-auto", Some(ChatMode::FullAuto)),
        ("full_auto", Some(ChatMode::FullAuto)),
        ("Full Auto", Some(ChatMode::FullAuto)),
        ("fullauto", Some(ChatMode::FullAuto)),
        ("full", None),
        ("", None),
    ] {
        assert_eq!(ChatMode::parse(typed), mode, "{typed:?}");
    }
    for mode in ChatMode::ALL {
        assert_eq!(ChatMode::parse(mode.value()), Some(mode));
    }
}

#[test]
fn stepping_through_the_modes_never_reaches_full_auto() {
    for (provider, options, cycle) in [
        (
            ProviderId::Claude,
            claude_options("default", CLAUDE_MODES),
            vec![ChatMode::Auto, ChatMode::Plan, ChatMode::Ask],
        ),
        (
            ProviderId::Codex,
            Vec::new(),
            vec![ChatMode::Auto, ChatMode::Ask, ChatMode::Auto],
        ),
    ] {
        let mut settings = ChatSettings::new(provider, ChatMode::Ask, None);
        settings.connect(&[], &options);
        let mut mode = ChatMode::Ask;
        for expected in cycle {
            mode = settings.mode_after(mode);
            assert_eq!(mode, expected, "{provider:?}");
        }
        assert_eq!(settings.mode_after(ChatMode::FullAuto), ChatMode::Ask);
    }
}

#[test]
fn plan_is_only_active_once_claude_reports_it() -> Result<(), String> {
    let (mut settings, _) = claude(ChatMode::Ask);
    let changes = settings.set_mode(ChatMode::Plan)?;
    assert_eq!(
        changes,
        [
            SettingChange::Approval(ApprovalMode::Ask),
            set("mode", "plan")
        ]
    );
    assert_eq!(settings.mode(), ChatMode::Ask);
    assert_eq!(settings.pending_mode(), Some(ChatMode::Plan));

    settings.observe(&claude_options("plan", CLAUDE_MODES));
    assert_eq!(settings.mode(), ChatMode::Plan);
    assert_eq!(settings.pending_mode(), None);

    let changes = settings.set_mode(ChatMode::Auto)?;
    assert_eq!(
        changes,
        [
            SettingChange::Approval(ApprovalMode::Auto),
            set("mode", "auto")
        ]
    );
    Ok(())
}

#[test]
fn a_refused_mode_is_not_shown_as_active() -> Result<(), String> {
    let (mut settings, _) = claude(ChatMode::Ask);
    settings.set_mode(ChatMode::Plan)?;
    assert!(settings.note_error("Could not switch Claude Code to its 'plan' mode: refused"));
    assert_eq!(settings.mode(), ChatMode::Ask);
    assert_eq!(settings.pending_mode(), None);
    assert!(!settings.note_error("The network is down"));
    Ok(())
}

#[test]
fn a_mode_claude_changed_itself_is_shown() {
    let (mut settings, _) = claude(ChatMode::Ask);
    settings.observe(&claude_options("bypassPermissions", CLAUDE_MODES));
    assert_eq!(settings.mode(), ChatMode::FullAuto);
    settings.observe(&claude_options("auto", CLAUDE_MODES));
    assert_eq!(settings.mode(), ChatMode::Auto);
}

#[test]
fn planning_from_full_auto_does_not_return_to_it() -> Result<(), String> {
    let (mut settings, _) = claude(ChatMode::FullAuto);
    settings.set_mode(ChatMode::Plan)?;
    assert_eq!(settings.approval(), ApprovalMode::Ask);

    let (mut settings, _) = claude(ChatMode::Auto);
    settings.set_mode(ChatMode::Plan)?;
    assert_eq!(settings.approval(), ApprovalMode::Auto);
    // Subagents ask as long as the chat only plans.
    assert_eq!(settings.subagent_approval(), ApprovalMode::Ask);
    Ok(())
}

#[test]
fn a_switch_keeps_the_mode_unless_the_new_agent_does_not_have_it() -> Result<(), String> {
    for mode in [ChatMode::Ask, ChatMode::Auto, ChatMode::FullAuto] {
        let (mut settings, _) = claude(mode);
        settings.switch_to(ProviderId::Codex);
        let outcome = settings.connect(&[], &[]);
        assert_eq!(settings.mode(), mode);
        assert_eq!(outcome.notices, Vec::<String>::new());
    }

    let (mut settings, _) = claude(ChatMode::Auto);
    settings.set_mode(ChatMode::Plan)?;
    settings.observe(&claude_options("plan", CLAUDE_MODES));
    settings.switch_to(ProviderId::Codex);
    let outcome = settings.connect(&[], &[]);
    assert_eq!(settings.mode(), ChatMode::Ask);
    assert_eq!(
        outcome.changes,
        [SettingChange::Approval(ApprovalMode::Ask)]
    );
    assert_eq!(
        outcome.notices,
        ["Codex has no plan mode. The chat is back in Ask."]
    );

    // Another Claude account plans on.
    let (mut settings, _) = claude(ChatMode::Ask);
    settings.set_mode(ChatMode::Plan)?;
    settings.switch_to(ProviderId::Claude);
    let outcome = settings.connect(&[], &claude_options("default", CLAUDE_MODES));
    assert!(outcome.changes.contains(&set("mode", "plan")));
    Ok(())
}

#[test]
fn a_model_without_plan_mode_goes_back_to_ask() -> Result<(), String> {
    let (mut settings, _) = claude(ChatMode::Ask);
    settings.set_mode(ChatMode::Plan)?;
    settings.observe(&claude_options("plan", CLAUDE_MODES));
    let outcome = settings.observe(&claude_options("default", &["default", "auto"]));
    assert_eq!(
        outcome.notices,
        ["Opus 5.6 has no plan mode. The chat is back in Ask."]
    );
    assert_eq!(settings.mode(), ChatMode::Ask);
    Ok(())
}

#[test]
fn a_provider_without_plan_mode_refuses_it_and_keeps_its_mode() {
    let (mut settings, _) = codex(None);
    assert_eq!(
        settings.set_mode(ChatMode::Plan),
        Err(String::from(
            "Codex has no plan mode. Available: ask, auto, full-auto."
        ))
    );
    assert_eq!(settings.mode(), ChatMode::Ask);
    assert!(!settings.modes().contains(&ChatMode::Plan));
}

#[test]
fn messages_wait_for_what_was_chosen_at_the_start() {
    for (mode, effort, holds) in [
        (ChatMode::Ask, None, false),
        (ChatMode::FullAuto, None, false),
        (ChatMode::Plan, None, true),
        (ChatMode::Ask, Some("high"), true),
    ] {
        let mut settings = ChatSettings::new(ProviderId::Claude, mode, effort.map(str::to_owned));
        assert_eq!(settings.holds_messages(), holds, "{mode:?} {effort:?}");
        settings.connect(&[], &claude_options("default", CLAUDE_MODES));
        assert!(!settings.holds_messages());
    }
    let (_, outcome) = claude(ChatMode::Plan);
    assert!(outcome.changes.contains(&set("mode", "plan")));
}

#[test]
fn messages_wait_when_the_mode_changed_since_the_start() -> Result<(), String> {
    let mut settings = ChatSettings::new(ProviderId::Codex, ChatMode::FullAuto, None);
    settings.set_mode(ChatMode::Ask)?;
    assert!(settings.holds_messages(), "Full Auto would still approve");
    settings.set_mode(ChatMode::FullAuto)?;
    assert!(!settings.holds_messages());
    Ok(())
}

#[test]
fn each_mode_approves_by_the_rules_of_the_editor() -> Result<(), String> {
    let cwd = Path::new("/tmp/project");
    let answer = |mode, command: &str| {
        let settings = ChatSettings::new(ProviderId::Codex, mode, None);
        settings.auto_answer(&command_request(command), cwd, false)
    };
    let once = Some(String::from("once"));
    assert_eq!(answer(ChatMode::Ask, "ls"), None);
    assert_eq!(answer(ChatMode::Auto, "ls"), once);
    assert_eq!(answer(ChatMode::Auto, "rm -rf /"), None);
    assert_eq!(answer(ChatMode::FullAuto, "rm -rf /"), once);

    let (mut settings, _) = claude(ChatMode::Auto);
    settings.set_mode(ChatMode::Plan)?;
    assert_eq!(
        settings.auto_answer(&command_request("ls"), cwd, true),
        None
    );
    Ok(())
}

#[test]
fn the_effort_goes_through_the_option_of_the_provider() -> Result<(), String> {
    let (mut settings, _) = codex(None);
    let values: Vec<&str> = settings
        .efforts()
        .iter()
        .map(|effort| effort.value.as_str())
        .collect();
    assert_eq!(values, ["low", "medium", "high", "xhigh"]);
    assert_eq!(
        settings.set_effort("XHigh")?,
        Some(set("reasoning_effort", "xhigh"))
    );
    assert_eq!(settings.effort_label().as_deref(), Some("xhigh"));

    let (mut settings, _) = claude(ChatMode::Ask);
    assert_eq!(settings.set_effort("max")?, Some(set("effort", "max")));
    // Claude did not take it.
    assert!(settings.note_error("Failed to update option 'effort': no"));
    assert_eq!(settings.effort_label().as_deref(), Some("high"));
    Ok(())
}

#[test]
fn an_effort_the_model_does_not_have_names_the_ones_it_has() {
    let (mut settings, _) = codex(None);
    assert_eq!(
        settings.set_effort("extreme"),
        Err(String::from(
            "Unknown effort 'extreme'. Big has: low, medium, high, xhigh."
        ))
    );
    let mut settings = ChatSettings::new(ProviderId::Cursor, ChatMode::Ask, None);
    settings.connect(&[], &[]);
    assert_eq!(
        settings.set_effort("high"),
        Err(String::from("Cursor has no effort levels."))
    );
}

#[test]
fn the_effort_chosen_at_the_start_is_checked_after_connecting() {
    let (settings, outcome) = codex(Some("xhigh"));
    assert!(outcome.changes.contains(&set("reasoning_effort", "xhigh")));
    assert_eq!(settings.effort_value(), Some("xhigh"));

    let (settings, outcome) = codex(Some("extreme"));
    assert_eq!(outcome.notices.len(), 1);
    assert_eq!(settings.effort_value(), Some("high"));
}

#[test]
fn a_model_change_shows_the_effort_that_really_applies() -> Result<(), String> {
    let (mut settings, _) = codex(None);
    settings.set_effort("xhigh")?;
    assert_eq!(settings.set_model("Small")?, set("model", "small"));
    let options = [
        option("model", "model", "small", &["big", "small"]),
        option("reasoning_effort", "thought_level", "xhigh", &["low"]),
    ];
    let outcome = settings.observe(&options);
    assert_eq!(outcome.changes, [set("reasoning_effort", "low")]);
    assert_eq!(outcome.notices.len(), 1);
    assert_eq!(settings.effort_label().as_deref(), Some("low"));
    assert_eq!(settings.model_label().as_deref(), Some("Small"));
    Ok(())
}

#[test]
fn an_unknown_model_is_refused() {
    let (mut settings, _) = codex(None);
    assert_eq!(
        settings.set_model("huge"),
        Err(String::from("Unknown model 'huge'. Available: big, small."))
    );
}
