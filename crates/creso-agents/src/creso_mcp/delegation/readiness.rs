//! On-demand readiness checks. Never return account probe output or credentials to a caller.

use std::path::Path;

use creso_core::agent_delegation::AgentDelegationSettings;
use serde_json::{Value, json};

use super::ResolvedTarget;
use crate::cli_manager::{probe_account_hint, resolve_binary};
use crate::protocol::acp::probe_acp_readiness;
use crate::protocol::codex::probe_codex_sign_in;
use crate::workspace_trust::WORKSPACE_TRUST_HINT;
use crate::{AccountProfile, CredentialStore, ProviderId, is_workspace_trust_error};

const SIGN_IN: &str = "Signed out. Sign in to this account in Settings → Providers.";
const INSTALL: &str = "CLI not installed. Install it in Settings → Providers.";
const CHECK_FAILED: &str = "Could not check the CLI. Re-check it in Settings → Providers.";

/// Recognize known failures, checking trust before any generic sign-in hint.
fn problem_for_error(error: &str) -> Option<String> {
    if is_workspace_trust_error(error) {
        return Some(WORKSPACE_TRUST_HINT.to_owned());
    }
    let lower = error.to_lowercase();
    if [
        "not signed in",
        "not logged in",
        "signed out",
        "authentication required",
        "auth required",
        "login required",
        "unauthenticated",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        return Some(SIGN_IN.to_owned());
    }
    if lower.contains("cli is not installed") || lower.contains("command not found") {
        return Some(INSTALL.to_owned());
    }
    None
}

/// Preserve other provider errors instead of guessing that the user needs to sign in.
#[must_use]
pub fn start_error(error: &str) -> String {
    problem_for_error(error).unwrap_or_else(|| error.to_owned())
}

impl ResolvedTarget {
    /// Probe once per configured account at listing time. Runs CLI processes and must only be
    /// called off the UI thread. Return a short, safe hint on failure.
    #[must_use]
    pub fn readiness_problem(&self, custom_binary: Option<&Path>, cwd: &Path) -> Option<String> {
        let Some(binary) = resolve_binary(self.provider, custom_binary) else {
            return Some(INSTALL.to_owned());
        };
        let profile = self.profile.as_ref();
        if profile.is_some_and(AccountProfile::is_model_server) {
            return None;
        }
        if profile.is_some_and(AccountProfile::uses_api_key) {
            let stored =
                CredentialStore::for_user().map_or(Ok(false), |store| store.is_set(self.provider));
            return match stored {
                Ok(true) => None,
                Ok(false) => Some(String::from(
                    "Set the account's API key in Settings → Providers.",
                )),
                Err(err) => {
                    let provider = self.provider.as_str();
                    tracing::warn!(provider, %err, "Could not read an API key");
                    Some(String::from("The account's API key could not be read."))
                }
            };
        }
        let result = match (self.provider, profile) {
            (ProviderId::Claude, Some(account)) => {
                probe_account_hint(self.provider, &binary, account, cwd).map(|hint| hint.is_some())
            }
            (ProviderId::Codex, _) => {
                probe_codex_sign_in(&binary, profile, cwd).map_err(|err| err.to_string())
            }
            _ => probe_acp_readiness(self.provider, &binary, profile, cwd)
                .map(|()| true)
                .map_err(|err| err.to_string()),
        };
        match result {
            Ok(true) => None,
            Ok(false) => Some(SIGN_IN.to_owned()),
            Err(err) => Some(problem_for_error(&err).unwrap_or_else(|| CHECK_FAILED.to_owned())),
        }
    }
}

/// Format a listing with the probe results (and known usage limits) and current role
/// definitions.
///
/// Keep legacy role tags as strings, with the additional metadata in a separate array.
/// `other_provider` marks targets whose provider differs from `chat_provider`.
#[must_use]
pub fn targets_json(
    targets: &[ResolvedTarget],
    settings: &AgentDelegationSettings,
    chat_provider: Option<ProviderId>,
    problem: impl Fn(&ResolvedTarget) -> Option<String>,
) -> Value {
    let entries = targets.iter().map(|target| {
        let problem = problem(target);
        let mut entry = json!({
            "id": target.id,
            "agent": target.label(),
            "provider": target.provider.as_str(),
            "profile": target.profile.as_ref().map(|profile| &profile.label),
            "model": target.model,
            "roles": target.roles,
            "role_definitions": target.roles.iter().map(|role| settings.role(role)).collect::<Vec<_>>(),
            "read_only": target.provider.supports_read_only(),
            "ready": problem.is_none(),
            "other_provider": chat_provider.is_some_and(|chat| chat != target.provider),
        });
        if let Some(object) = entry.as_object_mut() {
            if let Some(effort) = &target.effort {
                object.insert("effort".to_owned(), json!(effort.value));
            }
            if let Some(problem) = problem {
                object.insert("problem".to_owned(), Value::String(problem));
            }
        }
        entry
    }).collect::<Vec<_>>();
    json!({
        "targets": entries,
        "max_parallel": settings.max_parallel,
        "timeout_minutes": settings.timeout_minutes,
    })
}
