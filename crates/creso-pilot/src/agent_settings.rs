//! The Pilot settings an agent may read and propose changing through CresoEdit's MCP server.
//!
//! Environment variables, providers and accounts, the full-auto confirmation, and switching to
//! "Merge into the base branch" stay manual.

use creso_core::agent_settings::{get_path, patch};
use serde_json::{Map, Value};

use crate::settings::{FinishMode, PilotSettings};

/// Pilot settings agents may read and change.
pub const AGENT_KEYS: &[&str] = &[
    "pickup_label",
    "base_branch",
    "finish",
    "merged_remote_branch",
    "retry_minutes",
    "notifications",
    "max_parallel",
    "checks_one_at_a_time",
];

/// The settings of [`AGENT_KEYS`] as a JSON object.
#[must_use]
pub fn agent_view(settings: &PilotSettings) -> Value {
    let tree = serde_json::to_value(settings).unwrap_or(Value::Null);
    let values: Map<String, Value> = AGENT_KEYS
        .iter()
        .map(|key| {
            (
                (*key).to_owned(),
                get_path(&tree, key).cloned().unwrap_or(Value::Null),
            )
        })
        .collect();
    Value::Object(values)
}

/// `settings` with `key` set to `value`.
///
/// # Errors
///
/// Returns a message for the agent when the key is not one of [`AGENT_KEYS`], the value does
/// not fit, or the change would turn on merging into the base branch.
pub fn change(settings: &PilotSettings, key: &str, value: &Value) -> Result<PilotSettings, String> {
    if !AGENT_KEYS.contains(&key) {
        return Err(format!(
            "`{key}` is not a Pilot setting agents can change. Allowed: {}.",
            AGENT_KEYS.join(", ")
        ));
    }
    let next = patch(settings, key, value, |next: &mut PilotSettings| {
        next.max_parallel = next.max_parallel.clamp(1, crate::settings::MAX_PARALLEL);
        next.retry_minutes = next.retry_minutes.max(1);
    })
    .map_err(|reason| format!("Invalid value for Pilot `{key}`: {reason}"))?;
    if next.finish == FinishMode::MergeIntoBase && settings.finish != FinishMode::MergeIntoBase {
        return Err(String::from(
            "Switching Creso Pilot to \"Merge into the base branch\" can only be done by the user.",
        ));
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{AGENT_KEYS, agent_view, change};
    use crate::settings::{FinishMode, PilotSettings};

    #[test]
    fn agents_change_only_the_listed_keys() -> Result<(), String> {
        let settings = PilotSettings::default();
        let next = change(&settings, "max_parallel", &json!(3))?;
        assert_eq!(next.max_parallel, 3);
        let next = change(&settings, "base_branch", &json!("develop"))?;
        assert_eq!(next.base_branch.as_deref(), Some("develop"));
        assert!(change(&settings, "env", &json!([])).is_err());
        assert!(change(&settings, "full_auto_confirmed", &json!(true)).is_err());
        assert!(change(&settings, "max_parallel", &json!(9)).is_err());
        assert!(change(&settings, "notifications", &json!("yes")).is_err());
        let view = agent_view(&settings);
        assert_eq!(
            view.as_object().map(serde_json::Map::len),
            Some(AGENT_KEYS.len())
        );
        assert!(view.get("env").is_none());
        Ok(())
    }

    #[test]
    fn merging_into_the_base_branch_stays_manual() -> Result<(), String> {
        let settings = PilotSettings::default();
        assert!(
            change(&settings, "finish", &json!("merge_into_base"))
                .err()
                .is_some_and(|err| err.contains("only be done by the user"))
        );
        let merging = PilotSettings {
            finish: FinishMode::MergeIntoBase,
            ..PilotSettings::default()
        };
        assert_eq!(
            change(&merging, "finish", &json!("open_pr"))?.finish,
            FinishMode::OpenPr
        );
        Ok(())
    }
}
