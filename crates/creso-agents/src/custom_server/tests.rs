use std::error::Error;
use std::io::{Read as _, Write as _};

use serde_json::{Value, json};

use super::launch::{KEY_VAR, print_key_command, qwen_settings};
use super::models::endpoint_support;
use super::url::anthropic_root;
use super::{
    CUSTOM_SERVER_PROVIDERS, CustomServerChat, LLAMA_CPP_BASE_URL, LM_STUDIO_BASE_URL, ServerModel,
    check_server, codex_server_error, model_from_option_value, model_option_value,
    normalize_base_url, parse_server_models, supports_custom_server,
};
use crate::server_chat::{ChatServer, ServerChat, prepare_chat, prepare_or_report};
use crate::{
    ALL_PROVIDERS, AgentProfilesConfig, ApiKey, CredentialStore, ProviderId, SessionLaunchSpec,
};

const KEY: &str = "sk-very-secret";
const URL: &str = "http://127.0.0.1:1234/v1";

fn server(key: Option<&str>) -> Result<CustomServerChat, crate::AgentError> {
    let model = |id: &str, context_window| ServerModel {
        id: id.to_owned(),
        context_window,
    };
    Ok(CustomServerChat {
        name: String::from("My \"box\""),
        base_url: URL.to_owned(),
        key: key.map(ApiKey::new).transpose()?,
        models: vec![
            model("openai/gpt-oss-20b", Some(32_768)),
            model("qwen3-4b", None),
        ],
    })
}

fn spec(provider: ProviderId, cwd: &str) -> SessionLaunchSpec {
    SessionLaunchSpec {
        provider,
        binary: std::path::PathBuf::from("/nonexistent/agent"),
        profile: None,
        cwd: std::path::PathBuf::from(cwd),
        resume_remote_id: None,
        initial_model: Some(String::from("gpt-5.5")),
        initial_config: std::collections::BTreeMap::new(),
        approval_mode: crate::ApprovalMode::Ask,
        codex_network_access: true,
        oneshot_text: false,
        access: crate::SessionAccess::Interactive,
        extra_env: vec![(String::from("CARGO_TARGET_DIR"), String::from("/t"))],
        restore_cwd: None,
        mcp_servers: Vec::new(),
        system_instructions: None,
    }
}

fn env_value<'a>(env: &'a [(String, String)], name: &str) -> Option<&'a str> {
    env.iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// Reads one request with its body. Closing a connection with unread data resets it on Windows,
/// and the client loses the answer.
fn read_request(stream: &mut std::net::TcpStream) -> String {
    let mut request = Vec::new();
    let mut chunk = [0_u8; 2048];
    loop {
        let text = String::from_utf8_lossy(&request).to_lowercase();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .and_then(|length| length.trim().parse().ok())
                .unwrap_or(0);
            if body.len() >= length {
                break;
            }
        }
        match stream.read(&mut chunk) {
            Ok(read) if read > 0 => request.extend(chunk.iter().take(read)),
            _ => break,
        }
    }
    String::from_utf8_lossy(&request).into_owned()
}

/// Serves the `answers` (status line and body) one connection each and returns the base URL and
/// the requests it got.
fn serve(
    answers: Vec<(&'static str, &'static str)>,
) -> std::io::Result<(String, std::sync::mpsc::Receiver<String>)> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/v1", listener.local_addr()?);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for (status, body) in answers {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let _ = tx.send(read_request(&mut stream));
            let length = body.len();
            let _ = stream.write_all(
                format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}")
                    .as_bytes(),
            );
        }
    });
    Ok((url, rx))
}

/// Message of a failed check of `url`.
fn check_error(url: &str, key: Option<&str>) -> Result<String, Box<dyn Error>> {
    let key = key.map(ApiKey::new).transpose()?;
    match check_server("Box", url, key.as_ref()) {
        Ok(check) => Err(format!("unexpected success: {check:?}").into()),
        Err(err) => Ok(err.to_string()),
    }
}

#[test]
fn addresses_become_base_urls() -> Result<(), crate::AgentError> {
    for (raw, expected) in [
        ("http://127.0.0.1:1234/v1", URL),
        (" 127.0.0.1:1234 ", URL),
        ("http://127.0.0.1:1234/", URL),
        ("HTTP://127.0.0.1:1234/v1/", URL),
        ("127.0.0.1:1234/v1/chat/completions", URL),
        ("127.0.0.1:1234/v1/models/", URL),
        ("http://127.0.0.1:1234/v1/responses", URL),
        ("127.0.0.1:1234/completions", URL),
        ("127.0.0.1:1234/v1/messages", URL),
        ("Workstation.local:8080", "http://workstation.local:8080/v1"),
        ("https://ai.example.com", "https://ai.example.com/v1"),
        ("https://example.com/API/v1", "https://example.com/API/v1"),
        (
            "example.com/v1beta/openai/",
            "http://example.com/v1beta/openai",
        ),
        ("[::1]:8080", "http://[::1]:8080/v1"),
    ] {
        assert_eq!(normalize_base_url(raw)?, expected, "{raw}");
    }
    for preset in [LM_STUDIO_BASE_URL, LLAMA_CPP_BASE_URL] {
        assert_eq!(normalize_base_url(preset)?, preset);
    }
    Ok(())
}

#[test]
fn unusable_addresses_are_refused_without_repeating_them() {
    for raw in [
        "",
        "   ",
        "ftp://example.com",
        "file:///etc/passwd",
        "http://",
        "http:///v1",
        "http://:8080",
        "localhost:port",
        "localhost:99999",
        "localhost:0",
        "my server:8080",
        "http://user:sk-very-secret@example.com/v1",
        "http://example.com/v1?key=sk-very-secret",
        "http://example.com/v1#x",
    ] {
        let message = normalize_base_url(raw).map_err(|err| err.to_string());
        assert!(
            message.as_ref().is_err_and(|err| !err.contains(KEY)),
            "{raw}: {message:?}"
        );
    }
}

#[test]
fn parses_the_model_lists_of_known_servers() {
    let list = json!({ "object": "list", "data": [
        { "id": "qwen3-4b", "object": "model", "context_length": 40_960,
          "meta": { "n_ctx": 32_768, "n_ctx_train": 262_144 } },
        { "id": "openai/gpt-oss-20b", "object": "model", "owned_by": "organization_owner" },
        { "id": "text-embedding-nomic-embed-text-v1.5", "object": "model" },
        { "id": "meta-llama/Llama-3.1-8B", "max_model_len": 8192, "meta": null },
        { "id": "qwen3-4b" },
        { "id": "  " },
        { "object": "model" },
    ]});
    let models = parse_server_models(&list).unwrap_or_default();
    let found: Vec<_> = models
        .iter()
        .map(|m| (m.id.as_str(), m.context_window))
        .collect();
    assert_eq!(
        found,
        [
            ("qwen3-4b", Some(32_768)),
            ("openai/gpt-oss-20b", None),
            ("meta-llama/Llama-3.1-8B", Some(8192)),
        ]
    );
    assert_eq!(
        parse_server_models(&json!({ "data": [] })),
        Some(Vec::new())
    );
    // LM Studio answers unknown endpoints with status 200.
    let error = json!({ "error": "Unexpected endpoint or method. (GET /models)" });
    assert_eq!(parse_server_models(&error), None);
    assert_eq!(parse_server_models(&json!("<html>")), None);
}

#[test]
fn the_answer_to_an_empty_request_tells_whether_an_endpoint_exists() {
    let missing_input = r#"{"error":{"message":"'input' is required"}}"#;
    assert_eq!(endpoint_support(400, missing_input), Some(true));
    assert_eq!(endpoint_support(422, "{}"), Some(true));
    assert_eq!(endpoint_support(200, "{}"), Some(true));
    let unknown = r#"{"error":"Unexpected endpoint or method. (POST /v1/responses)"}"#;
    assert_eq!(endpoint_support(200, unknown), Some(false));
    let not_found = r#"{"error":{"message":"File Not Found"}}"#;
    assert_eq!(endpoint_support(404, not_found), Some(false));
    let no_model = r#"{"error":{"message":"The model `` does not exist."}}"#;
    assert_eq!(endpoint_support(404, no_model), Some(true));
    assert_eq!(endpoint_support(405, ""), Some(false));
    assert_eq!(endpoint_support(401, ""), None);
    let llama_cpp = r#"{"error":{"code":500,"message":"'messages' is required"}}"#;
    assert_eq!(endpoint_support(500, llama_cpp), Some(true));
    assert_eq!(endpoint_support(500, ""), None);
}

#[test]
fn a_check_sends_the_key_and_finds_models_and_apis() -> Result<(), Box<dyn Error>> {
    let models = r#"{"data":[{"id":"qwen3-4b"}]}"#;
    let (url, requests) = serve(vec![
        ("200 OK", models),
        ("400 Bad Request", r#"{"error":{}}"#),
        ("422 Unprocessable Entity", r#"{"type":"error"}"#),
    ])?;
    let check = check_server("Box", &url, Some(&ApiKey::new(KEY)?))?;
    assert_eq!(check.models.len(), 1);
    assert_eq!(check.responses_api, Some(true));
    assert_eq!(check.messages_api, Some(true));
    let list = requests.recv()?.to_lowercase();
    assert!(list.starts_with("get /v1/models "), "{list}");
    assert!(list.contains("authorization: bearer sk-very-secret"));
    let probe = requests.recv()?.to_lowercase();
    assert!(probe.starts_with("post /v1/responses "), "{probe}");
    assert!(probe.contains("authorization: bearer sk-very-secret"));
    let probe = requests.recv()?.to_lowercase();
    assert!(probe.starts_with("post /v1/messages "), "{probe}");
    assert!(probe.contains("authorization: bearer sk-very-secret"));

    // LM Studio before 0.4.1 answers the unknown endpoint with status 200.
    let unknown = r#"{"error":"Unexpected endpoint or method. (POST /v1/messages)"}"#;
    let (url, requests) = serve(vec![
        ("200 OK", models),
        ("404 Not Found", "{}"),
        ("200 OK", unknown),
    ])?;
    let check = check_server("Box", &url, None)?;
    assert_eq!(check.responses_api, Some(false));
    assert_eq!(check.messages_api, Some(false));
    assert!(!requests.recv()?.to_lowercase().contains("authorization"));
    Ok(())
}

#[test]
fn failed_checks_say_what_to_do_and_never_show_the_key() -> Result<(), Box<dyn Error>> {
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        format!("http://{}/v1", listener.local_addr()?)
    };
    let message = check_error(&closed, Some(KEY))?;
    assert!(message.contains("“Box” is not reachable at http://127.0.0.1:"));

    for (status, body, key, expected) in [
        ("401 Unauthorized", "{}", None, "needs an API key"),
        ("401 Unauthorized", "{}", Some(KEY), "refused the API key"),
        ("404 Not Found", "{}", None, "HTTP 404"),
        (
            "200 OK",
            "<html>",
            Some(KEY),
            "did not answer with a model list",
        ),
        (
            "200 OK",
            r#"{"error":"Unexpected endpoint"}"#,
            None,
            "usually ends in /v1",
        ),
    ] {
        let (url, _requests) = serve(vec![(status, body)])?;
        let message = check_error(&url, key)?;
        assert!(message.contains(expected), "{status}: {message}");
        assert!(!message.contains(KEY), "{message}");
    }
    Ok(())
}

#[test]
fn model_option_values_round_trip() {
    for provider in CUSTOM_SERVER_PROVIDERS {
        for model in ["qwen3-4b", "openai/gpt-oss-20b", "a (b)"] {
            let value = model_option_value(provider, model);
            assert_eq!(model_from_option_value(provider, &value), model);
            assert_eq!(model_from_option_value(provider, model), model);
        }
    }
    assert_eq!(
        model_option_value(ProviderId::OpenCode, "openai/gpt-oss-20b"),
        "cresoedit-server/openai/gpt-oss-20b"
    );
    assert_eq!(model_option_value(ProviderId::Qwen, "x"), "x(openai)");
    assert_eq!(model_option_value(ProviderId::Codex, "x"), "x");
}

#[test]
fn only_agents_that_can_use_a_server_are_offered() {
    let offered: Vec<_> = ALL_PROVIDERS
        .into_iter()
        .filter(|&provider| supports_custom_server(provider))
        .collect();
    assert_eq!(offered, CUSTOM_SERVER_PROVIDERS);
}

#[test]
fn codex_gets_a_responses_provider_that_names_the_key_variable() -> Result<(), Box<dyn Error>> {
    let args = server(Some(KEY))?.codex_args("openai/gpt-oss-20b");
    let values: Vec<_> = args.iter().filter(|arg| *arg != "-c").collect();
    assert_eq!(
        values,
        [
            r#"model_provider="cresoedit-server""#,
            r#"model_providers.cresoedit-server.name="My \"box\"""#,
            r#"model_providers.cresoedit-server.base_url="http://127.0.0.1:1234/v1""#,
            r#"model_providers.cresoedit-server.wire_api="responses""#,
            r#"model_providers.cresoedit-server.env_key="CRESOEDIT_SERVER_API_KEY""#,
            r#"shell_environment_policy.set.CRESOEDIT_SERVER_API_KEY="""#,
            "model_context_window=32768",
        ]
    );
    assert_eq!(
        server(Some(KEY))?.codex_env(),
        [(KEY_VAR.to_owned(), KEY.to_owned())]
    );

    let keyless = server(None)?;
    let args = keyless.codex_args("qwen3-4b");
    assert!(!args.iter().any(|arg| arg.contains(KEY_VAR)));
    assert!(!args.iter().any(|arg| arg.contains("model_context_window")));
    assert_eq!(keyless.codex_env(), Vec::new());
    Ok(())
}

#[test]
fn claude_gets_the_server_root_and_only_the_servers_key() -> Result<(), Box<dyn Error>> {
    let (env, file) = server(Some(KEY))?.acp_env(ProviderId::Claude, "openai/gpt-oss-20b", &[])?;
    assert!(file.is_none());
    // Claude Code appends `/v1/messages` itself.
    assert_eq!(
        env_value(&env, "ANTHROPIC_BASE_URL"),
        Some("http://127.0.0.1:1234")
    );
    assert_eq!(env_value(&env, "ANTHROPIC_AUTH_TOKEN"), Some(KEY));
    // Nothing else holds the key.
    let holders = env.iter().filter(|(_, value)| value.contains(KEY)).count();
    assert_eq!(holders, 1);
    for name in [
        "ANTHROPIC_MODEL",
        "ANTHROPIC_DEFAULT_OPUS_MODEL",
        "ANTHROPIC_DEFAULT_SONNET_MODEL",
        "ANTHROPIC_DEFAULT_HAIKU_MODEL",
        "ANTHROPIC_DEFAULT_FABLE_MODEL",
        "CLAUDE_CODE_SUBAGENT_MODEL",
    ] {
        assert_eq!(env_value(&env, name), Some("openai/gpt-oss-20b"), "{name}");
    }
    assert_eq!(
        env_value(&env, "CLAUDE_CODE_SUBAGENT_MODEL_FORCE"),
        Some("1")
    );
    assert_eq!(
        env_value(&env, "CLAUDE_CODE_MAX_CONTEXT_TOKENS"),
        Some("32768")
    );
    assert_eq!(
        env_value(&env, "CLAUDE_CODE_MAX_OUTPUT_TOKENS"),
        Some("4096")
    );
    let offered: Value =
        serde_json::from_str(env_value(&env, "CLAUDE_MODEL_CONFIG").unwrap_or_default())?;
    assert_eq!(
        offered,
        json!({ "availableModels": ["openai/gpt-oss-20b", "qwen3-4b"] })
    );

    let (env, _) = server(None)?.acp_env(ProviderId::Claude, "qwen3-4b", &[])?;
    // Without any token, Claude Code would use the user's own sign-in.
    assert_eq!(env_value(&env, "ANTHROPIC_AUTH_TOKEN"), Some("none"));
    assert_eq!(env_value(&env, "CLAUDE_CODE_MAX_CONTEXT_TOKENS"), None);
    assert_eq!(env_value(&env, "CLAUDE_CODE_MAX_OUTPUT_TOKENS"), None);
    Ok(())
}

#[test]
fn claude_never_uses_the_users_own_sign_in_or_address() -> Result<(), Box<dyn Error>> {
    let server = server(None)?;
    let chat = ServerChat {
        provider: ProviderId::Claude,
        models: server.model_infos(),
        model: String::from("qwen3-4b"),
        server: ChatServer::Custom(server),
    };
    let mut spec = spec(ProviderId::Claude, "/tmp");
    let secrets = [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_CUSTOM_HEADERS",
        "CLAUDE_CODE_OAUTH_TOKEN",
    ];
    for name in secrets {
        spec.extra_env.push((name.to_owned(), KEY.to_owned()));
    }
    spec.extra_env
        .push((String::from("CLAUDE_CODE_USE_BEDROCK"), String::from("1")));
    let (patched, _) = chat.launch_spec(&spec)?;
    let env = &patched.extra_env;
    assert!(!env.iter().any(|(_, value)| value.contains(KEY)));
    for name in ["ANTHROPIC_API_KEY", "CLAUDE_CODE_USE_BEDROCK"] {
        assert_eq!(env_value(env, name), Some(""), "{name}");
    }
    // Makes Claude Code ignore the keys and addresses in the user's settings files.
    assert_eq!(
        env_value(env, "CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST"),
        Some("1")
    );
    Ok(())
}

#[test]
fn claude_keeps_the_path_before_v1() {
    for (base_url, root) in [
        ("https://example.com/api/v1", "https://example.com/api"),
        ("http://box:8000/v1", "http://box:8000"),
        ("http://box/openai", "http://box/openai"),
    ] {
        assert_eq!(anthropic_root(base_url), root);
    }
}

#[test]
fn opencode_gets_a_provider_with_every_model() -> Result<(), Box<dyn Error>> {
    let (env, file) =
        server(Some(KEY))?.acp_env(ProviderId::OpenCode, "openai/gpt-oss-20b", &[])?;
    assert!(file.is_none());
    assert_eq!(env_value(&env, KEY_VAR), Some(KEY));
    let config = env_value(&env, "OPENCODE_CONFIG_CONTENT").unwrap_or_default();
    assert!(!config.contains(KEY));
    let config: Value = serde_json::from_str(config)?;
    assert_eq!(
        config,
        json!({
            "model": "cresoedit-server/openai/gpt-oss-20b",
            "providers": { "cresoedit-server": {
                "name": "My \"box\"",
                "package": "@opencode/ai/providers/openai-compatible",
                "settings": {
                    "baseURL": URL,
                    "apiKey": "{env:CRESOEDIT_SERVER_API_KEY}",
                },
                "models": {
                    "openai/gpt-oss-20b": {
                        "name": "openai/gpt-oss-20b",
                        "limit": { "context": 32_768, "output": 8192 },
                    },
                    "qwen3-4b": { "name": "qwen3-4b" },
                },
            }},
        })
    );
    let (env, _) = server(None)?.acp_env(ProviderId::OpenCode, "qwen3-4b", &[])?;
    assert_eq!(env_value(&env, KEY_VAR), None);
    let config = env_value(&env, "OPENCODE_CONFIG_CONTENT").unwrap_or_default();
    assert!(!config.contains("apiKey"));
    Ok(())
}

#[test]
fn copilot_gets_a_providers_file_without_the_key() -> Result<(), Box<dyn Error>> {
    let (env, file) = server(Some(KEY))?.acp_env(ProviderId::Copilot, "qwen3-4b", &[])?;
    let file = file.ok_or("expected a file")?;
    assert_eq!(env_value(&env, KEY_VAR), Some(KEY));
    assert_eq!(
        env_value(&env, "COPILOT_MODEL"),
        Some("cresoedit-server/qwen3-4b")
    );
    assert_eq!(
        env_value(&env, "COPILOT_PROVIDERS_CONFIG"),
        Some(&*file.to_string_lossy())
    );
    let text = std::fs::read_to_string(&file)?;
    assert!(!text.contains(KEY));
    let config: Value = serde_json::from_str(&text)?;
    assert_eq!(
        config.pointer("/providers/0/baseUrl"),
        Some(&json!("http://127.0.0.1:1234/v1"))
    );
    assert_eq!(
        config.pointer("/providers/0/apiKeyCommand"),
        Some(&json!(print_key_command(cfg!(windows))))
    );
    assert_eq!(
        config.pointer("/models/0/maxPromptTokens"),
        Some(&json!(24_576))
    );
    assert_eq!(
        config.pointer("/models/1"),
        Some(&json!({ "id": "qwen3-4b", "name": "qwen3-4b", "provider": "cresoedit-server" }))
    );
    let path = file.to_path_buf();
    drop(file);
    assert!(!path.exists());

    let (env, file) = server(None)?.acp_env(ProviderId::Copilot, "qwen3-4b", &[])?;
    assert_eq!(env_value(&env, KEY_VAR), None);
    let text = std::fs::read_to_string(file.ok_or("expected a file")?)?;
    assert!(!text.contains("apiKey"));
    Ok(())
}

#[test]
fn the_key_command_names_the_variable() {
    assert_eq!(
        print_key_command(false),
        "printenv CRESOEDIT_SERVER_API_KEY"
    );
    assert_eq!(
        print_key_command(true),
        "cmd /d /v:on /c \"echo !CRESOEDIT_SERVER_API_KEY!\""
    );
}

#[test]
fn qwen_settings_keep_the_system_wide_ones() -> Result<(), Box<dyn Error>> {
    let system = json!({
        "security": { "auth": { "selectedType": "qwen-oauth" }, "folderTrust": true },
        "modelProviders": { "openai": [{ "id": "old" }], "gemini": [{ "id": "g" }] },
        "model": "broken",
    });
    let settings = qwen_settings(&server(Some(KEY))?, "qwen3-4b", system);
    assert!(!settings.to_string().contains(KEY));
    assert_eq!(
        settings,
        json!({
            "security": { "auth": { "selectedType": "openai" }, "folderTrust": true },
            "model": { "name": "qwen3-4b" },
            "modelProviders": {
                "openai": [
                    {
                        "id": "openai/gpt-oss-20b",
                        "name": "openai/gpt-oss-20b",
                        "envKey": "CRESOEDIT_SERVER_API_KEY",
                        "baseUrl": URL,
                        "generationConfig": { "contextWindowSize": 32_768 },
                    },
                    {
                        "id": "qwen3-4b",
                        "name": "qwen3-4b",
                        "envKey": "CRESOEDIT_SERVER_API_KEY",
                        "baseUrl": URL,
                    },
                ],
                "gemini": [{ "id": "g" }],
            },
        })
    );
    Ok(())
}

#[test]
fn qwen_reads_the_system_file_its_environment_names() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let system = dir.path().join("settings.json");
    std::fs::write(&system, r#"{"ui":{"theme":"x"}}"#)?;
    let inherited = [(
        String::from("QWEN_CODE_SYSTEM_SETTINGS_PATH"),
        system.to_string_lossy().into_owned(),
    )];
    let (env, file) = server(None)?.acp_env(ProviderId::Qwen, "qwen3-4b", &inherited)?;
    let file = file.ok_or("expected a file")?;
    assert_eq!(
        env_value(&env, "QWEN_CODE_SYSTEM_SETTINGS_PATH"),
        Some(&*file.to_string_lossy())
    );
    assert_eq!(
        env_value(&env, "QWEN_CODE_SYSTEM_DEFAULTS_PATH"),
        Some(&*dir.path().join("system-defaults.json").to_string_lossy())
    );
    // Qwen Code refuses to start when the variable is empty.
    assert_eq!(env_value(&env, KEY_VAR), Some("none"));
    let settings: Value = serde_json::from_str(&std::fs::read_to_string(&file)?)?;
    assert_eq!(settings.pointer("/ui/theme"), Some(&json!("x")));

    std::fs::write(&system, "// comment\n{}")?;
    let err = server(None)?
        .acp_env(ProviderId::Qwen, "qwen3-4b", &inherited)
        .err()
        .map(|err| err.to_string());
    assert!(err.is_some_and(|message| message.contains("not plain JSON")));
    Ok(())
}

#[test]
fn a_chat_starts_on_a_model_of_the_server() -> Result<(), Box<dyn Error>> {
    let server = server(Some(KEY))?;
    let chat = ServerChat {
        provider: ProviderId::OpenCode,
        models: server.model_infos(),
        model: String::from("qwen3-4b"),
        server: ChatServer::Custom(server),
    };
    assert_eq!(chat.account_label(), "My \"box\"");
    let (patched, _) = chat.launch_spec(&spec(ProviderId::OpenCode, "/tmp"))?;
    assert_eq!(
        patched.initial_model.as_deref(),
        Some("cresoedit-server/qwen3-4b")
    );
    assert_eq!(
        env_value(&patched.extra_env, "CARGO_TARGET_DIR"),
        Some("/t")
    );
    let offered: Vec<_> = chat.agent_models().into_iter().map(|m| m.id).collect();
    assert_eq!(
        offered,
        [
            "cresoedit-server/openai/gpt-oss-20b",
            "cresoedit-server/qwen3-4b"
        ]
    );
    // The key does not show when a chat is logged.
    assert!(!format!("{chat:?}").contains(KEY));
    Ok(())
}

#[test]
fn preparing_a_chat_reads_the_key_and_picks_a_model() -> Result<(), Box<dyn Error>> {
    let models = r#"{"data":[{"id":"a"},{"id":"b"}]}"#;
    let (url, requests) = serve(vec![("200 OK", models)])?;
    let mut config = AgentProfilesConfig::default();
    let id = config.save_custom_server(None, "Box", &url)?;
    config.set_custom_server_has_key(&id, true);
    config.remember_server_model(Some("opencode:server-box"), "cresoedit-server/b");
    let mut spec = spec(ProviderId::OpenCode, "/tmp");
    spec.profile = config.profile_by_id("opencode:server-box").cloned();

    let dir = tempfile::tempdir()?;
    let store = CredentialStore::new(dir.path());
    let missing = prepare_chat(&spec, Some(&store)).err();
    assert!(missing.is_some_and(|err| err.to_string().contains("is missing")));

    store.store_server(&id, &ApiKey::new(KEY)?)?;
    let chat = prepare_chat(&spec, Some(&store))?.ok_or("expected a server chat")?;
    assert_eq!(chat.model, "b");
    assert!(requests.recv()?.contains(KEY));

    spec.cwd = std::path::PathBuf::from("ssh://build-box/home/me/project");
    let remote = prepare_chat(&spec, Some(&store)).err();
    assert!(remote.is_some_and(|err| err.to_string().contains("not available in SSH projects")));

    // Chats on other profiles never ask the server.
    spec.profile = config.profile_by_id("opencode-default").cloned();
    assert_eq!(prepare_chat(&spec, Some(&store))?, None);
    Ok(())
}

#[test]
fn a_server_without_models_ends_the_chat_with_a_clear_error() -> Result<(), Box<dyn Error>> {
    let (url, _requests) = serve(vec![("200 OK", r#"{"data":[]}"#)])?;
    let mut config = AgentProfilesConfig::default();
    config.save_custom_server(None, "Box", &url)?;
    let mut spec = spec(ProviderId::Copilot, "/tmp");
    spec.profile = config.profile_by_id("copilot:server-box").cloned();
    let (tx, rx) = async_channel::unbounded();
    assert!(prepare_or_report(4, &spec, &tx).is_err());
    assert!(matches!(
        rx.try_recv()?,
        crate::AgentEvent::Error { local_id: 4, ref message } if message.contains("offers no models")
    ));
    assert!(matches!(
        rx.try_recv()?,
        crate::AgentEvent::Exited { local_id: 4, .. }
    ));
    Ok(())
}

#[test]
fn a_failed_server_is_named_instead_of_openai() {
    let demand = "We're currently experiencing high demand, which may cause temporary errors.";
    for params in [
        json!({"error": {"message": demand}, "willRetry": false}),
        json!({"message": demand}),
        json!({"error": {"message": "failed", "codexErrorInfo": "internalServerError"}}),
    ] {
        let message = codex_server_error("Workstation", "error", &params);
        assert!(
            message.is_some_and(|text| text.contains("“Workstation”") && !text.contains("demand"))
        );
    }
    let other = json!({"error": {"message": "context window exceeded", "codexErrorInfo": {"httpConnectionFailed": {}}}});
    assert_eq!(codex_server_error("Workstation", "error", &other), None);
    let turn = json!({"message": demand});
    assert_eq!(
        codex_server_error("Workstation", "turn/completed", &turn),
        None
    );
}
