use serde_json::{Value, json};

use super::launch::{acp_env, codex_args, codex_env, model_from_option_value, model_option_value};
use super::{DEFAULT_OLLAMA_HOST, OllamaSettings, normalize_host, parse_ollama_tags};
use crate::server_chat::{ChatServer, ServerChat, pick_model, prepare_chat, prepare_or_report};
use crate::{ConfigOption, ConfigOptionChoice, ModelInfo, ProviderId};

const HOST: &str = "http://127.0.0.1:11434";

fn model(name: &str) -> ModelInfo {
    ModelInfo {
        id: name.to_owned(),
        display_name: name.to_owned(),
        description: None,
        is_default: false,
    }
}

fn chat(provider: ProviderId) -> ServerChat {
    ServerChat {
        provider,
        server: ChatServer::Ollama(HOST.to_owned()),
        models: vec![model("qwen3:4b"), model("llama3.2")],
        model: String::from("qwen3:4b"),
    }
}

fn env_value<'a>(env: &'a [(String, String)], name: &str) -> Option<&'a str> {
    env.iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

#[test]
fn settings_are_off_by_default_on_the_local_host() {
    let settings = OllamaSettings::default();
    assert!(!settings.enabled);
    assert_eq!(settings.base_url(), DEFAULT_OLLAMA_HOST);
    assert!(settings.is_default());
}

#[test]
fn hosts_are_normalized() {
    assert_eq!(normalize_host(""), DEFAULT_OLLAMA_HOST);
    assert_eq!(normalize_host("  "), DEFAULT_OLLAMA_HOST);
    assert_eq!(
        normalize_host("http://gpu-box:11434/"),
        "http://gpu-box:11434"
    );
    assert_eq!(normalize_host("gpu-box:11434"), "http://gpu-box:11434");
    assert_eq!(normalize_host("https://ollama.lan"), "https://ollama.lan");
}

#[test]
fn parses_the_installed_models() {
    let tags = json!({
        "models": [
            { "name": "qwen3:4b", "model": "qwen3:4b", "details": { "parameter_size": "4.0B" } },
            { "model": "llama3.2:latest" },
            { "name": "qwen3:4b" },
            { "name": "  " },
            { "size": 12 }
        ]
    });
    let models = parse_ollama_tags(&tags);
    let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["qwen3:4b", "llama3.2:latest"]);
    assert_eq!(
        models.first().and_then(|m| m.description.as_deref()),
        Some("4.0B · Ollama")
    );
    assert_eq!(parse_ollama_tags(&json!({})), Vec::<ModelInfo>::new());
    assert_eq!(
        parse_ollama_tags(&json!({ "models": "nope" })),
        Vec::<ModelInfo>::new()
    );
}

#[test]
fn codex_gets_the_ollama_launch_provider() {
    let args = codex_args(HOST);
    assert_eq!(
        args,
        [
            "-c",
            "model_provider=\"ollama-launch\"",
            "-c",
            "model_providers.ollama-launch.name=\"Ollama\"",
            "-c",
            "model_providers.ollama-launch.base_url=\"http://127.0.0.1:11434/v1/\"",
            "-c",
            "model_providers.ollama-launch.wire_api=\"responses\"",
        ]
    );
    assert_eq!(env_value(&codex_env(), "OPENAI_API_KEY"), Some("ollama"));
}

#[test]
fn codex_host_cannot_break_out_of_the_toml_string() {
    let args = codex_args("http://x\"\nmodel=\"evil\\");
    assert!(args.contains(&String::from(
        "model_providers.ollama-launch.base_url=\"http://x\\\"\\nmodel=\\\"evil\\\\/v1/\""
    )));
}

#[test]
fn opencode_gets_an_ollama_provider_with_every_model() -> Result<(), serde_json::Error> {
    let models = [model("qwen3:4b"), model("llama3.2")];
    let env = acp_env(ProviderId::OpenCode, HOST, "qwen3:4b", &models);
    assert_eq!(env.len(), 1);
    let raw = env_value(&env, "OPENCODE_CONFIG_CONTENT").unwrap_or_default();
    let config: Value = serde_json::from_str(raw)?;
    let at = |path: &str| config.pointer(path).and_then(Value::as_str);
    assert_eq!(at("/model"), Some("ollama/qwen3:4b"));
    assert_eq!(at("/providers/ollama/name"), Some("Ollama"));
    assert_eq!(
        at("/providers/ollama/package"),
        Some("@opencode/ai/providers/openai-compatible")
    );
    assert_eq!(
        at("/providers/ollama/settings/baseURL"),
        Some("http://127.0.0.1:11434/v1")
    );
    assert_eq!(
        at("/providers/ollama/models/llama3.2/name"),
        Some("llama3.2")
    );
    assert_eq!(
        at("/providers/ollama/models/qwen3:4b/name"),
        Some("qwen3:4b")
    );
    Ok(())
}

#[test]
fn claude_gets_the_ollama_launch_environment() -> Result<(), serde_json::Error> {
    let env = acp_env(ProviderId::Claude, HOST, "qwen3:4b", &[model("qwen3:4b")]);
    assert_eq!(env_value(&env, "ANTHROPIC_BASE_URL"), Some(HOST));
    assert_eq!(env_value(&env, "ANTHROPIC_AUTH_TOKEN"), Some("ollama"));
    assert_eq!(env_value(&env, "ANTHROPIC_API_KEY"), Some(""));
    for name in [
        "ANTHROPIC_MODEL",
        "ANTHROPIC_DEFAULT_OPUS_MODEL",
        "ANTHROPIC_DEFAULT_SONNET_MODEL",
        "ANTHROPIC_DEFAULT_HAIKU_MODEL",
        "ANTHROPIC_DEFAULT_FABLE_MODEL",
        "ANTHROPIC_DEFAULT_MODEL",
        "CLAUDE_CODE_SUBAGENT_MODEL",
        "CLAUDE_CODE_WORKFLOW_SUBAGENT_MODEL",
    ] {
        assert_eq!(env_value(&env, name), Some("qwen3:4b"), "{name}");
    }
    let config: Value =
        serde_json::from_str(env_value(&env, "CLAUDE_MODEL_CONFIG").unwrap_or_default())?;
    assert_eq!(config, json!({ "availableModels": ["qwen3:4b"] }));
    assert_eq!(acp_env(ProviderId::Cursor, HOST, "qwen3:4b", &[]), []);
    Ok(())
}

#[test]
fn claude_never_uses_the_users_own_anthropic_settings() -> Result<(), crate::AgentError> {
    const OWN: &str = "the-users-own";
    let mut spec = crate::hub::SessionLaunchSpec {
        provider: ProviderId::Claude,
        binary: std::path::PathBuf::from("/nonexistent/agent"),
        profile: None,
        cwd: std::path::PathBuf::from("/tmp"),
        resume_remote_id: None,
        initial_model: None,
        initial_config: std::collections::BTreeMap::new(),
        approval_mode: crate::ApprovalMode::Ask,
        codex_network_access: true,
        oneshot_text: false,
        access: crate::SessionAccess::Interactive,
        extra_env: Vec::new(),
        restore_cwd: None,
        mcp_servers: Vec::new(),
        system_instructions: None,
    };
    let inherited = [
        "ANTHROPIC_BASE_URL",
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_CUSTOM_HEADERS",
        "ANTHROPIC_MODEL",
        "ANTHROPIC_SMALL_FAST_MODEL",
        "ANTHROPIC_DEFAULT_OPUS_MODEL",
        "ANTHROPIC_DEFAULT_SONNET_MODEL",
        "ANTHROPIC_DEFAULT_HAIKU_MODEL",
        "ANTHROPIC_DEFAULT_FABLE_MODEL",
        "ANTHROPIC_DEFAULT_MODEL",
        "CLAUDE_CODE_SUBAGENT_MODEL",
        "CLAUDE_CODE_WORKFLOW_SUBAGENT_MODEL",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_VERTEX",
    ];
    for name in inherited {
        spec.extra_env.push((name.to_owned(), OWN.to_owned()));
    }
    let (patched, _) = chat(ProviderId::Claude).launch_spec(&spec)?;
    let env = &patched.extra_env;
    assert!(!env.iter().any(|(_, value)| value == OWN));
    // Each one is set, so the value CresoEdit's own process inherited does not apply either.
    for name in inherited {
        assert!(env_value(env, name).is_some(), "{name}");
    }
    // Makes Claude Code ignore the `env` block and `apiKeyHelper` of its settings files.
    assert_eq!(
        env_value(env, "CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST"),
        Some("1")
    );
    // Subagents run on the chat's model, whatever their definition names.
    assert_eq!(
        env_value(env, "CLAUDE_CODE_SUBAGENT_MODEL_FORCE"),
        Some("1")
    );
    Ok(())
}

#[test]
fn model_option_values_round_trip() {
    assert_eq!(
        model_option_value(ProviderId::OpenCode, "qwen3:4b"),
        "ollama/qwen3:4b"
    );
    assert_eq!(
        model_option_value(ProviderId::Claude, "qwen3:4b"),
        "qwen3:4b"
    );
    assert_eq!(
        model_from_option_value(ProviderId::OpenCode, "ollama/qwen3:4b"),
        "qwen3:4b"
    );
    assert_eq!(
        model_from_option_value(ProviderId::OpenCode, "opencode/big-pickle"),
        "opencode/big-pickle"
    );
    assert_eq!(
        model_from_option_value(ProviderId::Codex, "qwen3:4b"),
        "qwen3:4b"
    );
}

#[test]
fn picks_the_requested_then_remembered_then_first_installed_model() {
    let models = [model("qwen3:4b"), model("llama3.2")];
    let name_of = |value: &str| model_from_option_value(ProviderId::OpenCode, value);
    let pick = |requested, remembered| pick_model(name_of, requested, remembered, &models);
    assert_eq!(
        pick(Some("ollama/llama3.2"), None).as_deref(),
        Some("llama3.2")
    );
    assert_eq!(
        pick(Some("gpt-5.5"), Some("llama3.2")).as_deref(),
        Some("llama3.2")
    );
    assert_eq!(
        pick(Some("gpt-5.5"), Some("gone")).as_deref(),
        Some("qwen3:4b")
    );
    assert_eq!(pick(None, None).as_deref(), Some("qwen3:4b"));
    assert_eq!(pick_model(name_of, Some("x"), None, &[]), None);
}

fn option(current: &str, values: &[&str]) -> ConfigOption {
    ConfigOption {
        id: String::from("model"),
        category: Some(String::from("model")),
        label: String::from("Model"),
        current_value: current.to_owned(),
        choices: values
            .iter()
            .map(|value| ConfigOptionChoice {
                value: (*value).to_owned(),
                label: (*value).to_owned(),
            })
            .collect(),
    }
}

fn values(option: Option<&ConfigOption>) -> Vec<String> {
    option.map_or_else(Vec::new, |opt| {
        opt.choices.iter().map(|c| c.value.clone()).collect()
    })
}

#[test]
fn model_picker_keeps_only_installed_models() {
    let opencode = chat(ProviderId::OpenCode);
    let mut options = vec![option(
        "ollama/llama3.2",
        &["opencode/big-pickle", "ollama/qwen3:4b", "ollama/llama3.2"],
    )];
    opencode.restrict_options(&mut options);
    assert_eq!(
        values(options.first()),
        ["ollama/qwen3:4b", "ollama/llama3.2"]
    );
    assert_eq!(
        options.first().map(|o| o.current_value.as_str()),
        Some("ollama/llama3.2")
    );

    let claude = chat(ProviderId::Claude);
    let mut options = vec![option("default", &["default", "qwen3:4b", "llama3.2"])];
    claude.restrict_options(&mut options);
    assert_eq!(values(options.first()), ["qwen3:4b", "llama3.2"]);
    assert_eq!(
        options.first().map(|o| o.current_value.as_str()),
        Some("qwen3:4b")
    );
}

#[test]
fn model_picker_lists_installed_models_when_the_agent_offers_none() {
    let claude = chat(ProviderId::Claude);
    let mut options = vec![option("opus", &["default", "opus", "sonnet"])];
    claude.restrict_options(&mut options);
    assert_eq!(values(options.first()), ["qwen3:4b", "llama3.2"]);
    assert_eq!(
        options.first().map(|o| o.current_value.as_str()),
        Some("qwen3:4b")
    );

    let mut effort_only = vec![ConfigOption {
        id: String::from("effort"),
        category: Some(String::from("thought_level")),
        label: String::from("Effort"),
        current_value: String::from("high"),
        choices: Vec::new(),
    }];
    claude.restrict_options(&mut effort_only);
    assert_eq!(effort_only.len(), 2);
    assert_eq!(values(effort_only.first()), ["qwen3:4b", "llama3.2"]);
}

#[test]
fn launch_spec_adds_the_environment_and_the_model() -> Result<(), crate::AgentError> {
    let spec = crate::hub::SessionLaunchSpec {
        provider: ProviderId::Claude,
        binary: std::path::PathBuf::from("claude-agent-acp"),
        profile: None,
        cwd: std::path::PathBuf::from("/tmp"),
        resume_remote_id: None,
        initial_model: Some(String::from("opus")),
        initial_config: std::collections::BTreeMap::new(),
        approval_mode: crate::ApprovalMode::Ask,
        codex_network_access: true,
        oneshot_text: false,
        access: crate::SessionAccess::Interactive,
        extra_env: vec![
            (String::from("ANTHROPIC_MODEL"), String::from("opus")),
            (String::from("CARGO_TARGET_DIR"), String::from("/t")),
        ],
        restore_cwd: None,
        mcp_servers: Vec::new(),
        system_instructions: None,
    };
    let (patched, file) = chat(ProviderId::Claude).launch_spec(&spec)?;
    assert!(file.is_none());
    assert_eq!(patched.initial_model.as_deref(), Some("qwen3:4b"));
    assert_eq!(
        env_value(&patched.extra_env, "CARGO_TARGET_DIR"),
        Some("/t")
    );
    assert_eq!(
        env_value(&patched.extra_env, "ANTHROPIC_MODEL"),
        Some("qwen3:4b")
    );
    let models = patched
        .extra_env
        .iter()
        .filter(|(name, _)| name == "ANTHROPIC_MODEL")
        .count();
    assert_eq!(models, 1);
    Ok(())
}

/// Serves one HTTP response on a local port and returns the host.
fn serve_once(status: &str, body: &'static str) -> std::io::Result<String> {
    use std::io::{Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let host = format!("http://{}", listener.local_addr()?);
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut request = [0_u8; 1024];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body.as_bytes());
        }
    });
    Ok(host)
}

#[test]
fn fetches_models_from_the_server() -> Result<(), Box<dyn std::error::Error>> {
    let host = serve_once("200 OK", r#"{"models":[{"name":"qwen3:4b"}]}"#)?;
    let models = super::fetch_ollama_models(&host)?;
    assert_eq!(models.first().map(|m| m.id.as_str()), Some("qwen3:4b"));
    Ok(())
}

#[test]
fn reports_unreachable_and_foreign_servers_clearly() -> Result<(), Box<dyn std::error::Error>> {
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        format!("http://{}", listener.local_addr()?)
    };
    let err = super::fetch_ollama_models(&closed)
        .err()
        .map(|e| e.to_string());
    assert!(err.is_some_and(|msg| msg.starts_with("Ollama is not reachable at http://127.0.0.1:")));

    let host = serve_once("200 OK", "<html>")?;
    let err = super::fetch_ollama_models(&host)
        .err()
        .map(|e| e.to_string());
    assert!(err.is_some_and(|msg| msg.contains("did not answer like Ollama")));

    let host = serve_once("404 Not Found", "{}")?;
    let err = super::fetch_ollama_models(&host)
        .err()
        .map(|e| e.to_string());
    assert!(err.is_some_and(|msg| msg.contains("HTTP 404")));
    Ok(())
}

#[test]
fn an_unreachable_server_ends_the_chat_with_a_clear_error() -> Result<(), Box<dyn std::error::Error>>
{
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        format!("http://{}", listener.local_addr()?)
    };
    let mut config = crate::AgentProfilesConfig::default();
    config.set_ollama_enabled(true);
    config.set_ollama_host(&closed);
    let spec = crate::hub::SessionLaunchSpec {
        provider: ProviderId::Codex,
        binary: std::path::PathBuf::from("/nonexistent/codex"),
        profile: config.profile_by_id("codex:ollama").cloned(),
        cwd: std::env::temp_dir(),
        resume_remote_id: None,
        initial_model: None,
        initial_config: std::collections::BTreeMap::new(),
        approval_mode: crate::ApprovalMode::Ask,
        codex_network_access: true,
        oneshot_text: false,
        access: crate::SessionAccess::Interactive,
        extra_env: Vec::new(),
        restore_cwd: None,
        mcp_servers: Vec::new(),
        system_instructions: None,
    };
    let (tx, rx) = async_channel::unbounded();
    assert!(prepare_or_report(4, &spec, &tx).is_err());
    let first = rx.try_recv()?;
    assert!(matches!(
        first,
        crate::AgentEvent::Error { local_id: 4, ref message } if message.contains("not reachable")
    ));
    assert!(matches!(
        rx.try_recv()?,
        crate::AgentEvent::Exited {
            local_id: 4,
            exit_code: None
        }
    ));

    // Chats on other profiles never ask Ollama.
    let mut cloud = spec;
    cloud.profile = config.profile_by_id("codex-default").cloned();
    assert!(matches!(prepare_or_report(4, &cloud, &tx), Ok(None)));
    assert!(rx.try_recv().is_err());
    Ok(())
}

#[test]
fn updates_without_a_model_option_stay_unchanged_and_picks_are_kept() {
    let mut claude = chat(ProviderId::Claude);
    claude.select("llama3.2");
    assert_eq!(claude.model, "llama3.2");
    let mut update = vec![option("opus", &["default", "opus"])];
    if let Some(opt) = update.first_mut() {
        opt.id = String::from("mode");
        opt.category = Some(String::from("mode"));
    }
    let before = update.clone();
    claude.restrict_update(&mut update);
    assert_eq!(update, before);

    let mut opencode = chat(ProviderId::OpenCode);
    opencode.select("ollama/llama3.2");
    let mut options = vec![option("opencode/big-pickle", &["opencode/big-pickle"])];
    opencode.restrict_update(&mut options);
    assert_eq!(
        options.first().map(|o| o.current_value.as_str()),
        Some("ollama/llama3.2")
    );
}

#[test]
fn ssh_projects_cannot_use_the_ollama_account() {
    let mut config = crate::AgentProfilesConfig::default();
    config.set_ollama_enabled(true);
    let spec = crate::hub::SessionLaunchSpec {
        provider: ProviderId::OpenCode,
        binary: std::path::PathBuf::from("opencode"),
        profile: config.profile_by_id("opencode:ollama").cloned(),
        cwd: std::path::PathBuf::from("ssh://build-box/home/me/project"),
        resume_remote_id: None,
        initial_model: None,
        initial_config: std::collections::BTreeMap::new(),
        approval_mode: crate::ApprovalMode::Ask,
        codex_network_access: true,
        oneshot_text: false,
        access: crate::SessionAccess::Interactive,
        extra_env: Vec::new(),
        restore_cwd: None,
        mcp_servers: Vec::new(),
        system_instructions: None,
    };
    let err = prepare_chat(&spec, None).err().map(|e| e.to_string());
    assert!(err.is_some_and(|msg| msg.contains("not available in SSH projects")));
}
