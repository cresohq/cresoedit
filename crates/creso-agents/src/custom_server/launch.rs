//! How each agent is pointed at a custom server. Every way here leaves the agent's own
//! configuration files alone and passes the API key only through the environment: arguments and
//! settings name the variable that holds it.
//!
//! Checked with Codex 0.179 (Responses API only), Claude Code 2.1.354 (Anthropic Messages API
//! only), `OpenCode` 2.4, GitHub Copilot CLI 1.0.129, and Qwen Code 0.29 (chat completions).

use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use tempfile::TempPath;

use super::url::anthropic_root;
use super::{CustomServerChat, ServerModel};
use crate::ollama::launch::{claude_server_env, codex_provider_args};
use crate::{AgentError, ProviderId};

/// Environment of an agent on a server, plus the temporary settings file it names, which has to
/// outlive the agent.
pub(super) type ServerEnv = (Vec<(String, String)>, Option<TempPath>);

/// Provider ID the agents know the server by. Not one users would pick for their own.
pub(super) const PROVIDER_ID: &str = "cresoedit-server";
/// Variable that carries the server's API key.
pub(super) const KEY_VAR: &str = "CRESOEDIT_SERVER_API_KEY";
/// What Qwen Code and Claude Code get for a server without a key: Qwen Code refuses to start on
/// an empty variable, and Claude Code would use the user's own sign-in.
const PLACEHOLDER_KEY: &str = "none";
/// Qwen Code's ID of the OpenAI-compatible protocol, part of its model option values.
const QWEN_AUTH_TYPE: &str = "openai";
const QWEN_SETTINGS_VAR: &str = "QWEN_CODE_SYSTEM_SETTINGS_PATH";
const QWEN_DEFAULTS_VAR: &str = "QWEN_CODE_SYSTEM_DEFAULTS_PATH";

/// The value the agent's model option uses for the server's model `model`.
pub(crate) fn model_option_value(provider: ProviderId, model: &str) -> String {
    match provider {
        ProviderId::OpenCode | ProviderId::Copilot => format!("{PROVIDER_ID}/{model}"),
        ProviderId::Qwen => format!("{model}({QWEN_AUTH_TYPE})"),
        _ => model.to_owned(),
    }
}

/// The server's model behind the agent's model option value `value` (inverse of
/// [`model_option_value`]).
pub(crate) fn model_from_option_value(provider: ProviderId, value: &str) -> String {
    let model = match provider {
        ProviderId::OpenCode | ProviderId::Copilot => value
            .strip_prefix(PROVIDER_ID)
            .and_then(|rest| rest.strip_prefix('/')),
        ProviderId::Qwen => value
            .strip_suffix(')')
            .and_then(|rest| rest.strip_suffix(QWEN_AUTH_TYPE))
            .and_then(|rest| rest.strip_suffix('(')),
        _ => None,
    };
    model.unwrap_or(value).to_owned()
}

/// The variable with the server's key; empty for a server without one.
pub(super) fn key_env(chat: &CustomServerChat) -> Vec<(String, String)> {
    chat.key
        .iter()
        .map(|key| (KEY_VAR.to_owned(), key.expose().to_owned()))
        .collect()
}

/// See [`CustomServerChat::codex_args`].
pub(super) fn codex_args(chat: &CustomServerChat, model: &str) -> Vec<String> {
    let mut args = codex_provider_args(PROVIDER_ID, &chat.name, &chat.base_url);
    let mut set = |value: String| args.extend([String::from("-c"), value]);
    if chat.key.is_some() {
        set(format!(
            "model_providers.{PROVIDER_ID}.env_key=\"{KEY_VAR}\""
        ));
        // Codex writes the environment of its shell commands to `shell_snapshots` in its home,
        // which would leave the key there. This only adds one entry to the user's own policy.
        set(format!("shell_environment_policy.set.{KEY_VAR}=\"\""));
    }
    let context = chat.models.iter().find(|m| m.id == model);
    if let Some(tokens) = context.and_then(|model| model.context_window) {
        set(format!("model_context_window={tokens}"));
    }
    args
}

/// Claude Code environment. Claude Code applies the `env` block and the `apiKeyHelper` of the
/// user's and the project's settings after its own environment, so without
/// `CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST` they could send the chat to another address, or the
/// user's own key to this server. The variables set to nothing do the same when `CresoEdit`
/// itself inherited them.
pub(super) fn claude_env(chat: &CustomServerChat, model: &str) -> Vec<(String, String)> {
    let key = chat
        .key
        .as_ref()
        .map_or(PLACEHOLDER_KEY, |key| key.expose());
    let models = chat.models.iter().map(|model| model.id.as_str()).collect();
    let mut env = claude_server_env(anthropic_root(&chat.base_url), key, model, models);
    let mut set = |name: &str, value: &str| env.push((name.to_owned(), value.to_owned()));
    set("CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST", "1");
    for name in [
        "ANTHROPIC_CUSTOM_HEADERS",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CODE_USE_ANTHROPIC_AWS",
        "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_FOUNDRY",
        "CLAUDE_CODE_USE_MANTLE",
        "CLAUDE_CODE_USE_VERTEX",
    ] {
        set(name, "");
    }
    set("ANTHROPIC_DEFAULT_FABLE_MODEL", model);
    // Subagent definitions can name a cloud model.
    set("CLAUDE_CODE_SUBAGENT_MODEL_FORCE", "1");
    // Without it, some versions start every request differently, and the server has to read the
    // whole conversation again.
    set("CLAUDE_CODE_ATTRIBUTION_HEADER", "0");
    let context = chat.models.iter().find(|m| m.id == model);
    // Claude Code assumes a large window for models it does not know and never compacts in time.
    // It keeps room for an answer of up to 32,000 tokens, which leaves nothing of a small window:
    // it would compact after every message.
    if let Some(tokens) = context.and_then(|model| model.context_window) {
        set("CLAUDE_CODE_MAX_CONTEXT_TOKENS", &tokens.to_string());
        let share = if tokens < 64_000 { 8 } else { 4 };
        let answer = (tokens / share).min(32_000);
        set("CLAUDE_CODE_MAX_OUTPUT_TOKENS", &answer.to_string());
    }
    env
}

/// `OPENCODE_CONFIG_CONTENT` defining the server with its models. `OpenCode` merges it over the
/// user's own configuration, which stays untouched, and fills in `{env:…}` itself.
pub(super) fn opencode_env(chat: &CustomServerChat, model: &str) -> Vec<(String, String)> {
    let mut settings = json!({ "baseURL": chat.base_url });
    if chat.key.is_some() {
        insert(&mut settings, "apiKey", json!(format!("{{env:{KEY_VAR}}}")));
    }
    let models: Map<String, Value> = chat
        .models
        .iter()
        .map(|model| {
            let mut entry = json!({ "name": model.id });
            if let Some(context) = model.context_window {
                let limit = json!({ "context": context, "output": output_reserve(context) });
                insert(&mut entry, "limit", limit);
            }
            (model.id.clone(), entry)
        })
        .collect();
    let config = json!({
        "model": model_option_value(ProviderId::OpenCode, model),
        "providers": {
            PROVIDER_ID: {
                "name": chat.name,
                "package": "@opencode/ai/providers/openai-compatible",
                "settings": settings,
                "models": models,
            }
        }
    });
    let mut env = key_env(chat);
    env.push((String::from("OPENCODE_CONFIG_CONTENT"), config.to_string()));
    env
}

/// `COPILOT_PROVIDERS_CONFIG` naming a providers file with the server and its models. Copilot
/// reads it instead of the user's own `providers.json`. The file format has no reference to a
/// variable, but a command that prints the key.
pub(super) fn copilot_env(chat: &CustomServerChat, model: &str) -> Result<ServerEnv, AgentError> {
    let mut provider = json!({
        "name": PROVIDER_ID,
        "type": "openai",
        "baseUrl": chat.base_url,
    });
    if chat.key.is_some() {
        insert(
            &mut provider,
            "apiKeyCommand",
            json!(print_key_command(cfg!(windows))),
        );
    }
    let models: Vec<Value> = chat
        .models
        .iter()
        .map(|model| {
            let mut entry = json!({
                "id": model.id,
                "name": model.id,
                "provider": PROVIDER_ID,
            });
            // Without a limit, Copilot assumes 128,000 tokens and never compacts in time.
            if let Some(context) = model.context_window {
                let prompt = context - output_reserve(context);
                insert(&mut entry, "maxPromptTokens", json!(prompt));
            }
            entry
        })
        .collect();
    let file = write_settings(&json!({ "providers": [provider], "models": models }))?;
    let mut env = key_env(chat);
    env.push((
        String::from("COPILOT_PROVIDERS_CONFIG"),
        file.to_string_lossy().into_owned(),
    ));
    env.push((
        String::from("COPILOT_MODEL"),
        model_option_value(ProviderId::Copilot, model),
    ));
    Ok((env, Some(file)))
}

/// Shell command that prints the key from the environment. The Windows form works from `cmd` and
/// from PowerShell, and its late expansion keeps special characters in a key from being run.
pub(super) fn print_key_command(windows: bool) -> String {
    if windows {
        format!("cmd /d /v:on /c \"echo !{KEY_VAR}!\"")
    } else {
        format!("printenv {KEY_VAR}")
    }
}

/// `QWEN_CODE_SYSTEM_SETTINGS_PATH` naming a settings file with the server and its models. It is
/// the only layer above the user's own settings, so a system-wide file an administrator
/// installed is carried over.
pub(super) fn qwen_env(
    chat: &CustomServerChat,
    model: &str,
    inherited: &[(String, String)],
) -> Result<ServerEnv, AgentError> {
    let variable = |name: &str| {
        inherited
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, value)| PathBuf::from(value))
            .or_else(|| std::env::var_os(name).map(PathBuf::from))
            .filter(|path| !path.as_os_str().is_empty())
    };
    let system = variable(QWEN_SETTINGS_VAR).unwrap_or_else(qwen_system_settings);
    let file = write_settings(&qwen_settings(chat, model, read_settings(&system)?))?;
    let key = chat
        .key
        .as_ref()
        .map_or(PLACEHOLDER_KEY, |key| key.expose());
    let mut env = vec![
        (KEY_VAR.to_owned(), key.to_owned()),
        (
            QWEN_SETTINGS_VAR.to_owned(),
            file.to_string_lossy().into_owned(),
        ),
    ];
    // Qwen Code looks for the system defaults next to the system settings.
    if variable(QWEN_DEFAULTS_VAR).is_none() {
        env.push((
            QWEN_DEFAULTS_VAR.to_owned(),
            system
                .with_file_name("system-defaults.json")
                .to_string_lossy()
                .into_owned(),
        ));
    }
    Ok((env, Some(file)))
}

/// `system` (the installed system-wide settings) with the server as the only OpenAI-compatible
/// provider, selected with `model`.
pub(super) fn qwen_settings(chat: &CustomServerChat, model: &str, system: Value) -> Value {
    let models: Vec<Value> = chat
        .models
        .iter()
        .map(|ServerModel { id, context_window }| {
            let mut entry = json!({
                "id": id,
                "name": id,
                "envKey": KEY_VAR,
                "baseUrl": chat.base_url,
            });
            if let Some(tokens) = context_window {
                let config = json!({ "contextWindowSize": tokens });
                insert(&mut entry, "generationConfig", config);
            }
            entry
        })
        .collect();
    let mut settings = system;
    insert_at(
        &mut settings,
        &["security", "auth", "selectedType"],
        json!(QWEN_AUTH_TYPE),
    );
    insert_at(&mut settings, &["model", "name"], json!(model));
    insert_at(
        &mut settings,
        &["modelProviders", QWEN_AUTH_TYPE],
        json!(models),
    );
    settings
}

/// Where Qwen Code looks for system-wide settings.
fn qwen_system_settings() -> PathBuf {
    PathBuf::from(if cfg!(target_os = "macos") {
        "/Library/Application Support/QwenCode/settings.json"
    } else if cfg!(windows) {
        "C:\\ProgramData\\qwen-code\\settings.json"
    } else {
        "/etc/qwen-code/settings.json"
    })
}

/// The settings in the file `path`; empty when there is none.
fn read_settings(path: &Path) -> Result<Value, AgentError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(json!({})),
        Err(err) => return Err(err.into()),
    };
    serde_json::from_str(&text).map_err(|_| {
        AgentError::CustomServer(format!(
            "Qwen Code cannot use a custom server on this computer: its system settings at {} are not plain JSON.",
            path.display()
        ))
    })
}

/// Tokens of a context window of `context` kept free for the answer.
fn output_reserve(context: u32) -> u32 {
    (context / 4).min(32_000)
}

/// Sets `key` of the object `target`.
fn insert(target: &mut Value, key: &str, value: Value) {
    insert_at(target, &[key], value);
}

/// Sets the value at `path` below `target`, replacing what is not an object on the way.
fn insert_at(target: &mut Value, path: &[&str], value: Value) {
    let Some((key, rest)) = path.split_first() else {
        *target = value;
        return;
    };
    if !target.is_object() {
        *target = json!({});
    }
    if let Some(object) = target.as_object_mut() {
        let entry = object.entry((*key).to_owned()).or_insert(Value::Null);
        insert_at(entry, rest, value);
    }
}

/// Writes `settings` to a new temporary file only the user can read; it is deleted when the
/// returned path is dropped.
fn write_settings(settings: &Value) -> Result<TempPath, AgentError> {
    let mut file = tempfile::Builder::new()
        .prefix("cresoedit-server-")
        .suffix(".json")
        .tempfile()?;
    file.write_all(settings.to_string().as_bytes())?;
    Ok(file.into_temp_path())
}
