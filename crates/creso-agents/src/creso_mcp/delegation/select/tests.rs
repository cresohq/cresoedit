use creso_core::agent_delegation::AgentDelegationSettings;

use super::{SelectError, SelectionContext, select_target};
use crate::ProviderId;
use crate::creso_mcp::delegation::{DelegateRequest, ResolvedTarget};

fn target(id: &str, provider: ProviderId, roles: &[&str]) -> ResolvedTarget {
    ResolvedTarget {
        id: id.to_owned(),
        provider,
        profile: None,
        model: None,
        roles: roles.iter().map(|role| (*role).to_owned()).collect(),
        effort: None,
    }
}

fn request(target: Option<&str>, role: Option<&str>) -> DelegateRequest {
    DelegateRequest {
        task: String::from("t"),
        title: String::from("t"),
        target: target.map(str::to_owned),
        role: role.map(str::to_owned),
        background: false,
        read_only: false,
        files: Vec::new(),
    }
}

/// Picks with the chat on `chat`, targets whose id is in `limited` in their usage limit, and
/// `tried` already used. Returns the id and note, or the error.
fn pick(
    targets: &[ResolvedTarget],
    request: &DelegateRequest,
    chat: Option<ProviderId>,
    limited: &[&str],
    tried: &[String],
) -> Result<(String, Option<String>), SelectError> {
    let settings = AgentDelegationSettings::default();
    let problem = |t: &ResolvedTarget| {
        limited
            .contains(&t.id.as_str())
            .then(|| String::from("Usage limit, resets at 14:30"))
    };
    let context = SelectionContext {
        chat_provider: chat,
        settings: &settings,
        problem: &problem,
        tried,
    };
    select_target(targets, request, &context).map(|s| (s.target.id.clone(), s.note))
}

fn targets() -> Vec<ResolvedTarget> {
    vec![
        target("claude@opus", ProviderId::Claude, &["review", "fast"]),
        target("codex", ProviderId::Codex, &["review"]),
        target("cursor", ProviderId::Cursor, &["fast"]),
    ]
}

#[test]
fn read_only_roles_prefer_another_provider_than_the_chat() {
    let targets = targets();
    let review = request(None, Some("review"));
    let claude = Some(ProviderId::Claude);
    assert_eq!(
        pick(&targets, &review, claude, &[], &[]),
        Ok((String::from("codex"), None))
    );
    // A Codex chat gets the Claude review.
    assert_eq!(
        pick(&targets, &review, Some(ProviderId::Codex), &[], &[]).map(|p| p.0),
        Ok(String::from("claude@opus"))
    );
    // Writable roles keep the configured order.
    assert_eq!(
        pick(&targets, &request(None, Some("fast")), claude, &[], &[]).map(|p| p.0),
        Ok(String::from("claude@opus"))
    );
}

#[test]
fn same_provider_fallback_is_noted() -> Result<(), String> {
    let targets = targets();
    let (id, note) = pick(
        &targets,
        &request(None, Some("review")),
        Some(ProviderId::Claude),
        &["codex"],
        &[],
    )
    .map_err(|e| format!("{e:?}"))?;
    assert_eq!(id, "claude@opus");
    let note = note.ok_or("note")?;
    assert!(note.contains("same provider as this chat (Claude Code)"));
    Ok(())
}

#[test]
fn usage_limited_targets_are_skipped_and_nothing_ready_is_a_skip() -> Result<(), String> {
    let targets = targets();
    let fast = request(None, Some("fast"));
    assert_eq!(
        pick(&targets, &fast, None, &["claude@opus"], &[]).map(|p| p.0),
        Ok(String::from("cursor"))
    );
    let Err(SelectError::Skipped(reason)) = pick(
        &targets,
        &request(None, Some("review")),
        Some(ProviderId::Claude),
        &["claude@opus", "codex"],
        &[],
    ) else {
        return Err(String::from("expected a skip"));
    };
    assert!(reason.starts_with("No agent ready for `review`: Claude Code (Usage limit, resets at 14:30); Codex (Usage limit"));
    assert!(reason.contains("Do the task yourself"));
    assert!(reason.contains("cross-provider review was skipped"));
    // A role nobody has is a wrong request, not a skip.
    assert!(matches!(
        pick(&targets, &request(None, Some("docs")), None, &[], &[]),
        Err(SelectError::Rejected(_))
    ));
    assert!(matches!(
        pick(&[], &request(None, None), None, &[], &[]),
        Err(SelectError::Rejected(_))
    ));
    Ok(())
}

#[test]
fn explicit_ids_are_never_reordered_but_limits_refuse_them() -> Result<(), String> {
    let targets = targets();
    let claude = Some(ProviderId::Claude);
    assert_eq!(
        pick(
            &targets,
            &request(Some("claude@opus"), Some("review")),
            claude,
            &[],
            &[]
        ),
        Ok((String::from("claude@opus"), None))
    );
    let Err(SelectError::Skipped(reason)) = pick(
        &targets,
        &request(Some("codex"), None),
        claude,
        &["codex"],
        &[],
    ) else {
        return Err(String::from("expected a skip"));
    };
    assert!(reason.contains("Codex (Usage limit, resets at 14:30)"));
    assert!(matches!(
        pick(&targets, &request(Some("gemini"), None), claude, &[], &[]),
        Err(SelectError::Rejected(reason)) if reason.contains("claude@opus, codex, cursor")
    ));
    Ok(())
}

#[test]
fn a_retry_skips_targets_already_tried() {
    let targets = targets();
    let tried = [String::from("codex")];
    assert_eq!(
        pick(
            &targets,
            &request(None, Some("review")),
            Some(ProviderId::Claude),
            &[],
            &tried
        )
        .map(|p| p.0),
        Ok(String::from("claude@opus"))
    );
    let both = [String::from("codex"), String::from("claude@opus")];
    assert!(matches!(
        pick(&targets, &request(None, Some("review")), None, &[], &both),
        Err(SelectError::Rejected(_))
    ));
}
