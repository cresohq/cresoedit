use std::path::Path;
use std::time::Duration;

use async_channel::Receiver;
use serde_json::json;

use crate::ollama::launch;
use crate::protocol::jsonrpc::{IncomingRpc, JsonRpcProcess};
use crate::server_chat::ServerChat;
use crate::{AccountProfile, AgentError, AgentProfilesConfig};

pub(super) fn spawn(
    binary: &Path,
    cwd: &Path,
    profile: Option<&AccountProfile>,
    extra_env: &[(String, String)],
) -> Result<(JsonRpcProcess, Receiver<IncomingRpc>), AgentError> {
    spawn_chat(binary, cwd, profile, extra_env, None)
}

/// [`spawn`] for a chat: a chat on a custom server runs on it.
///
/// # Errors
///
/// Besides failed starts, refuses a custom server's profile without its `chat`: Codex would send
/// the request to `OpenAI` instead.
pub(super) fn spawn_chat(
    binary: &Path,
    cwd: &Path,
    profile: Option<&AccountProfile>,
    extra_env: &[(String, String)],
    chat: Option<&ServerChat>,
) -> Result<(JsonRpcProcess, Receiver<IncomingRpc>), AgentError> {
    let server = chat.and_then(|chat| Some((chat.custom_server()?, chat)));
    if server.is_none()
        && let Some(backend) = profile.and_then(|p| p.custom_server.as_ref())
    {
        return Err(AgentError::CustomServer(format!(
            "“{}” is only available in chats.",
            backend.name
        )));
    }
    let mut env = AgentProfilesConfig::launch_env(profile, cwd, extra_env, None)?;
    let mut args = codex_launch_args(profile);
    if args.len() > 1 {
        env.extend(launch::codex_env());
    }
    if let Some((server, chat)) = server {
        args.extend(server.codex_args(&chat.model));
        env.extend(server.codex_env());
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    JsonRpcProcess::spawn(binary, &args, cwd, &env)
}

/// `codex` arguments: `app-server`, plus the Ollama provider for a built-in Ollama profile.
fn codex_launch_args(profile: Option<&AccountProfile>) -> Vec<String> {
    let mut args = vec![String::from("app-server")];
    if let Some(backend) = profile.and_then(|p| p.ollama.as_ref()) {
        args.extend(launch::codex_args(&backend.host));
    }
    args
}

pub(super) fn initialize_codex_rpc(
    rpc: &JsonRpcProcess,
    timeout: Duration,
) -> Result<(), AgentError> {
    initialize_codex_client(rpc, timeout, false)
}

pub(super) fn initialize_codex_client(
    rpc: &JsonRpcProcess,
    timeout: Duration,
    experimental: bool,
) -> Result<(), AgentError> {
    rpc.call(
        "initialize",
        &json!({
            "clientInfo": {
                "name": "cresoedit",
                "title": "CresoEdit",
                "version": env!("CARGO_PKG_VERSION"),
            },
            "capabilities": { "experimentalApi": experimental }
        }),
        timeout,
    )?;
    rpc.notify("initialized", &json!({}))
}

#[cfg(test)]
mod tests {
    use super::{codex_launch_args, spawn};
    use crate::custom_server::custom_server_profile_id;
    use crate::{AgentProfilesConfig, ProviderId};

    #[test]
    fn a_custom_server_profile_never_falls_back_to_the_cloud() -> Result<(), crate::AgentError> {
        let mut config = AgentProfilesConfig::default();
        let id = config.save_custom_server(None, "Workstation", "127.0.0.1:1")?;
        let profile = config
            .profile_by_id(&custom_server_profile_id(ProviderId::Codex, &id))
            .cloned();
        assert!(profile.is_some());
        let dir = std::env::temp_dir();
        let started = spawn(&dir.join("missing-codex"), &dir, profile.as_ref(), &[]);
        assert!(matches!(started, Err(crate::AgentError::CustomServer(_))));
        Ok(())
    }

    #[test]
    fn only_ollama_profiles_add_the_ollama_provider() {
        let mut config = AgentProfilesConfig::default();
        let cloud = config.active_profile(ProviderId::Codex).cloned();
        assert_eq!(codex_launch_args(cloud.as_ref()), ["app-server"]);
        assert_eq!(codex_launch_args(None), ["app-server"]);

        config.set_ollama_enabled(true);
        let ollama = config.profile_by_id("codex:ollama").cloned();
        let args = codex_launch_args(ollama.as_ref());
        assert_eq!(args.first().map(String::as_str), Some("app-server"));
        assert!(args.contains(&String::from("model_provider=\"ollama-launch\"")));
    }
}
