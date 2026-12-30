use creso_core::agent_delegation::{AgentDelegationSettings, DelegationRole};

use super::{
    DelegationNote, delegation_guidance, delegation_reminder, prompt_with_context,
    prompt_with_note, strip_note, system_prompt_channel,
};
use crate::ProviderId;
use crate::creso_mcp::delegation::ResolvedTarget;

fn target(provider: ProviderId, roles: &[&str]) -> ResolvedTarget {
    ResolvedTarget {
        id: provider.as_str().to_owned(),
        provider,
        profile: None,
        model: None,
        roles: roles.iter().map(|role| (*role).to_owned()).collect(),
        effort: None,
    }
}

#[test]
fn guidance_lists_roles_of_usable_targets_only() -> Result<(), String> {
    let mut settings = AgentDelegationSettings::default();
    settings
        .save_role(
            None,
            DelegationRole {
                name: String::from("audit"),
                description: String::from("Check licenses"),
                read_only: true,
            },
        )
        .map_err(String::from)?;
    let targets = [
        target(ProviderId::Codex, &["review", "audit"]),
        target(ProviderId::Cursor, &["fast", "review"]),
    ];
    let text = delegation_guidance(&targets, &settings).ok_or("guidance")?;
    assert!(text.contains("instead of your own subagent or agent tool"));
    assert!(text.contains("Use the `review` role for reviews."));
    assert!(text.contains("- `review` (read-only): A second opinion"));
    assert!(text.contains("- `audit` (read-only): Check licenses"));
    assert!(text.contains("- `fast`: A quick"));
    assert!(!text.contains("- `explore`"));
    assert!(!text.contains("- `docs`"));

    let fast_only = delegation_guidance(&[target(ProviderId::Codex, &["fast"])], &settings)
        .ok_or("guidance")?;
    assert!(!fast_only.contains("for reviews"));
    let no_roles =
        delegation_guidance(&[target(ProviderId::Codex, &[])], &settings).ok_or("guidance")?;
    assert!(no_roles.contains("name a target id"));

    assert!(delegation_guidance(&[], &settings).is_none());
    assert!(delegation_reminder(&[], |_| None).is_none());
    Ok(())
}

#[test]
fn reminder_is_short_and_names_ready_roles() -> Result<(), String> {
    let targets = [
        target(ProviderId::Codex, &["review"]),
        target(ProviderId::Cursor, &["explore", "review"]),
    ];
    let reminder = delegation_reminder(&targets, |_| None).ok_or("reminder")?;
    assert_eq!(
        reminder,
        "Delegation is on: use `delegate_task` for subagents instead of your own agent tool; roles: review, explore."
    );
    assert!(reminder.split_whitespace().count() < 40);
    // A limited target's roles drop out of the reminder.
    let limited = delegation_reminder(&targets, |t| {
        (t.provider == ProviderId::Cursor).then(|| String::from("Usage limit"))
    })
    .ok_or("reminder")?;
    assert!(limited.ends_with("roles: review."));
    Ok(())
}

#[test]
fn reminder_says_when_nothing_is_ready() -> Result<(), String> {
    let targets = [target(ProviderId::Codex, &["review"])];
    let reminder = delegation_reminder(&targets, |_| {
        Some(String::from("Usage limit, resets at 14:30"))
    })
    .ok_or("reminder")?;
    assert_eq!(
        reminder,
        "Delegation is on, but no agent is ready: Codex (Usage limit, resets at 14:30). Use your own subagents for now."
    );
    // Once the target is ready again, the reminder switches back.
    let again = delegation_reminder(&targets, |_| None).ok_or("reminder")?;
    assert!(again.starts_with("Delegation is on: use `delegate_task`"));
    Ok(())
}

#[test]
fn note_goes_in_front_of_the_prompt_but_never_into_a_slash_command() {
    let note = DelegationNote::Reminder(String::from("Delegation is on."));
    assert_eq!(
        prompt_with_note("Fix the bug", &note).as_deref(),
        Some("<cresoedit-context>\nDelegation is on.\n</cresoedit-context>\n\nFix the bug")
    );
    assert!(prompt_with_note("/compact", &note).is_none());
    let wire = prompt_with_note("Fix the bug", &note).unwrap_or_default();
    assert_eq!(strip_note(&wire), "Fix the bug");
    let twice = prompt_with_context(&wire, "Answer briefly.").unwrap_or_default();
    assert_eq!(strip_note(&twice), "Fix the bug");
    assert_eq!(strip_note("Plain prompt"), "Plain prompt");
    assert!(prompt_with_note("  /review now", &note).is_none());
    assert!(system_prompt_channel(ProviderId::Claude));
    assert!(system_prompt_channel(ProviderId::Codex));
    assert!(!system_prompt_channel(ProviderId::Cursor));
    assert!(!system_prompt_channel(ProviderId::Qwen));
}
