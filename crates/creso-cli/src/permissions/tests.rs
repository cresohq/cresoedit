use std::path::PathBuf;

use creso_agents::{
    AgentPlan, PermissionOption, PermissionOptionKind, PermissionRequest, PlanDecision, PlanPhase,
    PlanTodo, PlanTodoStatus,
};

use super::{
    PermissionReply, deny_option_id, format_permission_prompt, format_plan_prompt,
    parse_permission_choice, reply_option_id,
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
fn formatter_includes_context_queued_count_and_sanitizes_escapes() {
    let req = PermissionRequest {
        request_id: String::from("req-1"),
        title: String::from("Run \x1b[31mshell\x1b[0m command"),
        detail: String::from("Deletes temp output\x1b[2J\n\n[permission required] fake"),
        tool_name: Some(String::from("run_command")),
        command: Some(String::from("rm -rf tmp\necho safe")),
        file_path: Some(PathBuf::from("/tmp/example")),
        crosses_sandbox_boundary: true,
        mcp_server: None,
        options: sample_options(),
    };
    let rendered = format_permission_prompt(&req, 2);
    assert!(rendered.contains(r"Run \x1b[31mshell\x1b[0m command (2 more queued)"));
    assert!(!rendered.contains('\x1b'));
    assert!(rendered.contains("rm -rf tmp\\necho safe"));
    assert!(rendered.contains("  | Deletes temp output"));
    assert!(rendered.contains("\n  | [permission required] fake\n"));
    assert!(rendered.contains("sandbox boundary"));
    assert!(rendered.contains("[1] Allow once (allow once)"));
    assert!(rendered.contains("default: deny"));
}

#[test]
fn plan_formatter_includes_overview_markdown_and_phases() {
    let plan = AgentPlan {
        request_id: String::from("plan-1"),
        tool_call_id: String::from("tc-1"),
        name: Some(String::from("Refactor CLI")),
        overview: Some(String::from("Split permissions and events")),
        plan_markdown: String::from("## Steps\n1. Queue prompts\x1b[31m\n2. Sanitize"),
        todos: Vec::new(),
        phases: vec![PlanPhase {
            name: String::from("Phase 1"),
            todos: vec![PlanTodo {
                id: String::from("t1"),
                content: String::from("Add queue tests"),
                status: PlanTodoStatus::Pending,
            }],
        }],
        decision: PlanDecision::Pending,
    };
    let rendered = format_plan_prompt(&plan, 0);
    assert!(rendered.contains("[plan approval required] Refactor CLI"));
    assert!(rendered.contains("overview:\n  | Split permissions and events"));
    assert!(rendered.contains("  | ## Steps\n  | 1. Queue prompts\\x1b[31m\n  | 2. Sanitize"));
    assert!(rendered.contains("Phase: Phase 1"));
    assert!(rendered.contains("- [Pending] Add queue tests"));
    assert!(rendered.contains("Accept plan? [y/N]: "));
    assert!(!rendered.contains('\x1b'));
}

#[test]
fn auto_approve_only_matches_unique_allow_once() {
    let mut req = PermissionRequest {
        request_id: String::from("r1"),
        title: String::from("Run command\x1b[31m"),
        tool_name: Some(String::from("bash")),
        command: Some(String::from("cargo test")),
        file_path: None,
        mcp_server: None,
        detail: String::new(),
        crosses_sandbox_boundary: true,
        options: vec![
            PermissionOption {
                option_id: String::from("allow"),
                label: String::from("Allow once"),
                kind: PermissionOptionKind::AllowOnce,
            },
            PermissionOption {
                option_id: String::from("deny"),
                label: String::from("Deny"),
                kind: PermissionOptionKind::RejectOnce,
            },
        ],
    };
    assert_eq!(
        super::auto_approve_option_id(&req).as_deref(),
        Some("allow")
    );
    let log = super::format_auto_approved_log(&req);
    assert!(log.starts_with("[auto-approved] "));
    assert!(log.contains("cargo test"));
    assert!(log.contains("[crosses sandbox boundary]"));
    assert!(!log.contains('\x1b'));

    // Never auto-approve AllowAlways without a unique AllowOnce.
    req.options = vec![PermissionOption {
        option_id: String::from("always"),
        label: String::from("Allow always"),
        kind: PermissionOptionKind::AllowAlways,
    }];
    assert_eq!(super::auto_approve_option_id(&req), None);

    // Never auto-approve ambiguous multiple AllowOnce options.
    req.options = vec![
        PermissionOption {
            option_id: String::from("a1"),
            label: String::from("Allow 1"),
            kind: PermissionOptionKind::AllowOnce,
        },
        PermissionOption {
            option_id: String::from("a2"),
            label: String::from("Allow 2"),
            kind: PermissionOptionKind::AllowOnce,
        },
    ];
    assert_eq!(super::auto_approve_option_id(&req), None);

    // Never auto-approve empty options.
    req.options.clear();
    assert_eq!(super::auto_approve_option_id(&req), None);
}
