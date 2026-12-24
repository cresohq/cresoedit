//! How each agent is started on Ollama: the same provider settings `ollama launch <agent>`
//! (Ollama 0.40.19) passes. Keep this mapping here so it is easy to update.

use std::fmt::Write as _;

use serde_json::{Map, Value, json};

use crate::{ModelInfo, ProviderId};

/// Codex provider ID. `ollama` itself is a reserved built-in ID that Codex refuses to override.
pub(crate) const CODEX_PROVIDER_ID: &str = "ollama-launch";
/// `OpenCode` provider ID; its model IDs are `ollama/<model>`.
const OPENCODE_PROVIDER_ID: &str = "ollama";
/// Token the agents send; Ollama ignores it, but the CLIs want one.
const PLACEHOLDER_KEY: &str = "ollama";

/// `codex app-server` arguments after `app-server` that select the Ollama provider at `host`.
pub(crate) fn codex_args(host: &str) -> Vec<String> {
    codex_provider_args(CODEX_PROVIDER_ID, "Ollama", &format!("{host}/v1/"))
}

/// `codex app-server` arguments that define the provider `id` (shown as `name`) at `base_url`
/// and select it. Codex only talks to the Responses API of a provider.
pub(crate) fn codex_provider_args(id: &str, name: &str, base_url: &str) -> Vec<String> {
    [
        format!("model_provider={}", toml_string(id)),
        format!("model_providers.{id}.name={}", toml_string(name)),
        format!("model_providers.{id}.base_url={}", toml_string(base_url)),
        format!("model_providers.{id}.wire_api={}", toml_string("responses")),
    ]
    .into_iter()
    .flat_map(|value| [String::from("-c"), value])
    .collect()
}

/// Environment of a Codex process on Ollama.
pub(crate) fn codex_env() -> Vec<(String, String)> {
    vec![(String::from("OPENAI_API_KEY"), PLACEHOLDER_KEY.to_owned())]
}

/// Environment of an ACP agent (`OpenCode`, Claude Code) on Ollama at `host`, starting on `model`
/// and able to switch to every model in `models`. Empty for other providers.
pub(crate) fn acp_env(
    provider: ProviderId,
    host: &str,
    model: &str,
    models: &[ModelInfo],
) -> Vec<(String, String)> {
    match provider {
        ProviderId::OpenCode => opencode_env(host, model, models),
        ProviderId::Claude => claude_env(host, model, models),
        _ => Vec::new(),
    }
}

/// The value the agent's model option uses for the Ollama model `model`.
pub(crate) fn model_option_value(provider: ProviderId, model: &str) -> String {
    if provider == ProviderId::OpenCode {
        format!("{OPENCODE_PROVIDER_ID}/{model}")
    } else {
        model.to_owned()
    }
}

/// The Ollama model behind the agent's model option value `value` (inverse of
/// [`model_option_value`]).
pub(crate) fn model_from_option_value(provider: ProviderId, value: &str) -> String {
    if provider == ProviderId::OpenCode
        && let Some(model) = value
            .strip_prefix(OPENCODE_PROVIDER_ID)
            .and_then(|rest| rest.strip_prefix('/'))
    {
        return model.to_owned();
    }
    value.to_owned()
}

/// `OPENCODE_CONFIG_CONTENT` defining the `ollama` provider with every installed model. `OpenCode`
/// merges it over the user's own configuration, which stays untouched.
fn opencode_env(host: &str, model: &str, models: &[ModelInfo]) -> Vec<(String, String)> {
    let mut listed = Map::new();
    for info in models {
        listed.insert(info.id.clone(), json!({ "name": info.display_name }));
    }
    if !listed.contains_key(model) {
        listed.insert(model.to_owned(), json!({ "name": model }));
    }
    let config = json!({
        "model": model_option_value(ProviderId::OpenCode, model),
        "providers": {
            OPENCODE_PROVIDER_ID: {
                "name": "Ollama",
                "package": "@opencode/ai/providers/openai-compatible",
                "settings": { "baseURL": format!("{host}/v1") },
                "models": Value::Object(listed),
            }
        }
    });
    vec![(String::from("OPENCODE_CONFIG_CONTENT"), config.to_string())]
}

/// Claude Code environment on Ollama at `host`.
fn claude_env(host: &str, model: &str, models: &[ModelInfo]) -> Vec<(String, String)> {
    let models = models.iter().map(|info| info.id.as_str()).collect();
    claude_server_env(host, PLACEHOLDER_KEY, model, models)
}

/// Claude Code environment on the server at `root` (the address before `/v1/messages`), which
/// gets `token` as its key. Besides what `ollama launch claude` sets, `ANTHROPIC_MODEL` replaces
/// its `--model` flag (the ACP adapter starts Claude Code itself), and `CLAUDE_MODEL_CONFIG`
/// lists the server's models so the adapter's model picker offers them.
///
/// Claude Code applies the `env` block and the `apiKeyHelper` of the user's and the project's
/// settings after its own environment, so without `CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST` they
/// could send the chat to another address, or the user's own key to this server. The variables
/// set to nothing do the same when `CresoEdit` itself inherited them.
pub(crate) fn claude_server_env<'a>(
    root: &str,
    token: &str,
    model: &'a str,
    mut available: Vec<&'a str>,
) -> Vec<(String, String)> {
    if !available.contains(&model) {
        available.insert(0, model);
    }
    let model_config = json!({ "availableModels": available }).to_string();
    [
        ("ANTHROPIC_BASE_URL", root),
        ("ANTHROPIC_AUTH_TOKEN", token),
        ("ANTHROPIC_API_KEY", ""),
        ("ANTHROPIC_MODEL", model),
        ("ANTHROPIC_DEFAULT_OPUS_MODEL", model),
        ("ANTHROPIC_DEFAULT_SONNET_MODEL", model),
        ("ANTHROPIC_DEFAULT_HAIKU_MODEL", model),
        ("ANTHROPIC_DEFAULT_FABLE_MODEL", model),
        ("ANTHROPIC_DEFAULT_MODEL", model),
        ("CLAUDE_CODE_SUBAGENT_MODEL", model),
        ("CLAUDE_CODE_WORKFLOW_SUBAGENT_MODEL", model),
        // Subagent definitions can name a cloud model.
        ("CLAUDE_CODE_SUBAGENT_MODEL_FORCE", "1"),
        ("CLAUDE_MODEL_CONFIG", model_config.as_str()),
        ("CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST", "1"),
        ("ANTHROPIC_CUSTOM_HEADERS", ""),
        // Older versions prefer it to the Haiku model for background tasks.
        ("ANTHROPIC_SMALL_FAST_MODEL", ""),
        ("CLAUDE_CODE_OAUTH_TOKEN", ""),
        ("CLAUDE_CODE_USE_ANTHROPIC_AWS", ""),
        ("CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD", ""),
        ("CLAUDE_CODE_USE_BEDROCK", ""),
        ("CLAUDE_CODE_USE_FOUNDRY", ""),
        ("CLAUDE_CODE_USE_MANTLE", ""),
        ("CLAUDE_CODE_USE_VERTEX", ""),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .collect()
}

/// `value` as a TOML basic string, so a host cannot break out of the `-c` override.
pub(crate) fn toml_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(ch));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}
