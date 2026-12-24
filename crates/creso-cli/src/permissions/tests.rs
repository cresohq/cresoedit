use std::path::PathBuf;

use creso_agents::{PermissionOption, PermissionOptionKind, PermissionRequest};

use super::{
    PermissionReply, deny_option_id, format_permission_prompt, parse_permission_choice,
    reply_option_id,
};

fn sample_options() -> Vec<PermissionOption> {
    vec![
        PermissionOption {
            option_id: String::from("allow_once"),
            label: String::from("Allow once"),
            kind: PermissionOptionKind::AllowOnce,
        },
        PermissionOption {
            option_id: String::from("allow_always"),
            label: String::from("Allow always"),
            kind: PermissionOptionKind::AllowAlways,
        },
        PermissionOption {
            option_id: String::from("reject_once"),
            label: String::from("Reject"),
            kind: PermissionOptionKind::RejectOnce,
        },
    ]
}

#[test]
fn empty_and_deny_inputs_never_approve() {
    let options = sample_options();
    for raw in ["", "   ", "n", "NO", "d", "deny", "reject"] {
        assert_eq!(
            parse_permission_choice(raw, &options),
            Some(PermissionReply::Deny),
            "input={raw:?}"
        );
    }
    assert_eq!(
        reply_option_id(PermissionReply::Deny, &options),
        "reject_once"
    );
    assert_eq!(deny_option_id(&[]), "");
}

#[test]
fn yes_only_matches_unique_allow_once() {
    let options = sample_options();
    assert_eq!(
        parse_permission_choice("y", &options),
        Some(PermissionReply::OptionId(String::from("allow_once")))
    );
    assert_eq!(
        parse_permission_choice("YES", &options),
        Some(PermissionReply::OptionId(String::from("allow_once")))
    );

    let only_always = vec![PermissionOption {
        option_id: String::from("always"),
        label: String::from("Always allow"),
        kind: PermissionOptionKind::AllowAlways,
    }];
    assert_eq!(parse_permission_choice("y", &only_always), None);
}

#[test]
fn numeric_and_id_selection_work_and_unknown_reprompts() {
    let options = sample_options();
    assert_eq!(
        parse_permission_choice("2", &options),
        Some(PermissionReply::OptionId(String::from("allow_always")))
    );
    assert_eq!(
        parse_permission_choice("reject_once", &options),
        Some(PermissionReply::OptionId(String::from("reject_once")))
    );
    assert_eq!(parse_permission_choice("0", &options), None);
    assert_eq!(parse_permission_choice("99", &options), None);
    assert_eq!(parse_permission_choice("maybe", &options), None);
}

#[test]
fn formatter_includes_context_and_sandbox_warning() {
    let req = PermissionRequest {
        request_id: String::from("req-1"),
        title: String::from("Run shell command"),
        detail: String::from("Deletes temp output"),
        tool_name: Some(String::from("run_command")),
        command: Some(String::from("rm -rf tmp")),
        file_path: Some(PathBuf::from("/tmp/example")),
        crosses_sandbox_boundary: true,
        mcp_server: None,
        options: sample_options(),
    };
    let rendered = format_permission_prompt(&req);
    assert!(rendered.contains("Run shell command"));
    assert!(rendered.contains("run_command"));
    assert!(rendered.contains("rm -rf tmp"));
    assert!(rendered.contains("sandbox boundary"));
    assert!(rendered.contains("[1] Allow once (allow once)"));
    assert!(rendered.contains("default: deny"));
}
