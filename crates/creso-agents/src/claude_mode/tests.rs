use super::{
    ClaudeModeSync, PERMISSION_OPTION_ID, PermissionChoice, claude_mode_for, is_claude_mode_option,
    permission_option, permission_value_grants_approvals, with_permission_option,
};
use crate::{ApprovalMode, ConfigOption, ConfigOptionChoice, ProviderId};

const ALL_MODES: [&str; 5] = [
    "default",
    "acceptEdits",
    "plan",
    "auto",
    "bypassPermissions",
];

fn choices(values: &[&str]) -> Vec<ConfigOptionChoice> {
    values
        .iter()
        .map(|value| ConfigOptionChoice {
            value: (*value).to_owned(),
            label: (*value).to_owned(),
        })
        .collect()
}

fn mode(current: &str, values: &[&str]) -> ConfigOption {
    ConfigOption {
        id: String::from("mode"),
        category: Some(String::from("mode")),
        label: String::from("Mode"),
        current_value: current.to_owned(),
        choices: choices(values),
    }
}

fn effort() -> ConfigOption {
    ConfigOption {
        id: String::from("effort"),
        category: Some(String::from("thought_level")),
        label: String::from("Effort"),
        current_value: String::from("high"),
        choices: choices(&["low", "high"]),
    }
}

#[test]
fn approval_modes_map_to_claude_modes() {
    let all = choices(&ALL_MODES);
    assert_eq!(claude_mode_for(ApprovalMode::Ask, &all), "default");
    assert_eq!(claude_mode_for(ApprovalMode::Auto, &all), "auto");
    assert_eq!(
        claude_mode_for(ApprovalMode::AutoApprove, &all),
        "bypassPermissions"
    );
    // An option without a choice list is trusted to take every mode.
    assert_eq!(claude_mode_for(ApprovalMode::Auto, &[]), "auto");
}

#[test]
fn modes_claude_does_not_offer_fall_back_to_asking() {
    // No auto mode for the model, no bypass as root: Claude asks and CresoEdit answers.
    let limited = choices(&["default", "acceptEdits", "plan"]);
    assert_eq!(claude_mode_for(ApprovalMode::Auto, &limited), "default");
    assert_eq!(
        claude_mode_for(ApprovalMode::AutoApprove, &limited),
        "default"
    );
}

#[test]
fn sync_sets_the_mode_once_on_connect() {
    let mut sync = ClaudeModeSync::new(ApprovalMode::Ask);
    assert_eq!(sync.next_request(), None, "nothing reported yet");
    sync.observe(&[effort(), mode("auto", &ALL_MODES)]);
    assert_eq!(sync.next_request(), Some("default"));
    // Claude refused and stayed in auto: no retry loop.
    assert_eq!(sync.next_request(), None);
    sync.observe(&[mode("auto", &ALL_MODES)]);
    assert_eq!(sync.next_request(), None);
}

#[test]
fn sync_skips_a_mode_that_is_already_set() {
    let mut sync = ClaudeModeSync::new(ApprovalMode::AutoApprove);
    sync.observe(&[mode("bypassPermissions", &ALL_MODES)]);
    assert_eq!(sync.next_request(), None);
}

#[test]
fn sync_follows_approval_changes() {
    let mut sync = ClaudeModeSync::new(ApprovalMode::Ask);
    sync.observe(&[mode("default", &ALL_MODES)]);
    assert_eq!(sync.next_request(), None);
    sync.set_approval(ApprovalMode::Auto);
    assert_eq!(sync.next_request(), Some("auto"));
    sync.applied("auto");
    sync.set_approval(ApprovalMode::Auto);
    assert_eq!(sync.next_request(), None, "already in auto");
}

#[test]
fn sync_keeps_plan_and_applies_the_approval_after_it() {
    let mut sync = ClaudeModeSync::new(ApprovalMode::Ask);
    sync.observe(&[mode("plan", &ALL_MODES)]);
    assert_eq!(sync.next_request(), None, "plan is kept on connect");
    sync.set_approval(ApprovalMode::AutoApprove);
    assert_eq!(sync.next_request(), None, "still planning");
    // The approved plan switched Claude to its own auto mode.
    sync.observe(&[mode("auto", &ALL_MODES)]);
    assert_eq!(sync.next_request(), Some("bypassPermissions"));
}

#[test]
fn sync_reapplies_the_approval_after_every_plan() {
    let mut sync = ClaudeModeSync::new(ApprovalMode::Ask);
    sync.observe(&[mode("default", &ALL_MODES)]);
    assert_eq!(sync.next_request(), None);
    sync.observe(&[mode("plan", &ALL_MODES)]);
    sync.observe(&[mode("auto", &ALL_MODES)]);
    assert_eq!(sync.next_request(), Some("default"));
}

#[test]
fn sync_keeps_modes_the_user_allowed_in_a_prompt() {
    let mut sync = ClaudeModeSync::new(ApprovalMode::Ask);
    sync.observe(&[mode("default", &ALL_MODES)]);
    assert_eq!(sync.next_request(), None);
    // "Yes, allow all edits this session" in a permission prompt.
    sync.observe(&[mode("acceptEdits", &ALL_MODES)]);
    assert_eq!(sync.next_request(), None);
}

#[test]
fn only_claudes_mode_is_replaced() {
    let options = [effort(), mode("default", &ALL_MODES)];
    assert!(is_claude_mode_option(ProviderId::Claude, &options[1]));
    assert!(!is_claude_mode_option(ProviderId::Cursor, &options[1]));
    assert_eq!(
        with_permission_option(ProviderId::Cursor, &options, ApprovalMode::Ask, false),
        options.to_vec()
    );
    let shown = with_permission_option(ProviderId::Claude, &options, ApprovalMode::Auto, false);
    let ids: Vec<&str> = shown.iter().map(|opt| opt.id.as_str()).collect();
    assert_eq!(ids, ["effort", PERMISSION_OPTION_ID]);
    assert_eq!(
        shown.get(1).map(|opt| opt.current_value.as_str()),
        Some("auto")
    );
}

#[test]
fn permission_option_shows_plan_and_full_auto_chats() {
    let planning = mode("plan", &ALL_MODES);
    let option = permission_option(ApprovalMode::Ask, false, Some(&planning));
    assert_eq!(option.current_value, "plan");
    let values: Vec<&str> = option.choices.iter().map(|c| c.value.as_str()).collect();
    assert_eq!(values, ["ask", "auto", "full_auto", "plan"]);

    let no_plan = mode("default", &["default"]);
    let option = permission_option(ApprovalMode::Ask, false, Some(&no_plan));
    assert_eq!(option.choices.len(), 3);
    assert_eq!(option.current_value, "ask");

    let pilot = permission_option(ApprovalMode::Ask, true, Some(&planning));
    assert_eq!(pilot.current_value, "full_auto");
    assert_eq!(pilot.choices.len(), 1);
}

#[test]
fn permission_values_parse() {
    assert_eq!(
        PermissionChoice::parse("ask"),
        Some(PermissionChoice::Approval(ApprovalMode::Ask))
    );
    assert_eq!(
        PermissionChoice::parse("full_auto"),
        Some(PermissionChoice::Approval(ApprovalMode::AutoApprove))
    );
    assert_eq!(
        PermissionChoice::parse("plan"),
        Some(PermissionChoice::Plan)
    );
    assert_eq!(PermissionChoice::parse("bypassPermissions"), None);
    assert!(permission_value_grants_approvals("auto"));
    assert!(permission_value_grants_approvals("full_auto"));
    assert!(!permission_value_grants_approvals("ask"));
    assert!(!permission_value_grants_approvals("plan"));
    assert!(!permission_value_grants_approvals("nonsense"));
}
