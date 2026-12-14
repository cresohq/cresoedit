use std::path::Path;
use std::time::Duration;

use async_channel::Receiver;
use serde_json::{Value, json};

use crate::protocol::jsonrpc::{IncomingRpc, JsonRpcProcess};
use crate::{AccountProfile, AgentError, AgentProfilesConfig, CredentialStore, ProviderId};

pub(super) fn spawn(
    provider: ProviderId,
    binary: &Path,
    cwd: &Path,
    profile: Option<&AccountProfile>,
    extra_env: &[(String, String)],
) -> Result<(JsonRpcProcess, Receiver<IncomingRpc>), AgentError> {
    let store = CredentialStore::for_user();
    let env = AgentProfilesConfig::launch_env(profile, cwd, extra_env, store.as_ref())?;
    JsonRpcProcess::spawn(binary, acp_launch_args(provider), cwd, &env)
}

const fn acp_launch_args(provider: ProviderId) -> &'static [&'static str] {
    match provider {
        ProviderId::Claude | ProviderId::Pi => &[],
        ProviderId::Copilot => &["--acp", "--stdio"],
        ProviderId::Qwen => &["--acp"],
        ProviderId::Grok => &["agent", "stdio"],
        ProviderId::Antigravity | ProviderId::Cursor | ProviderId::OpenCode | ProviderId::Codex => {
            &["acp"]
        }
    }
}

pub(crate) fn probe_acp_version(
    provider: ProviderId,
    binary: &Path,
    timeout: Duration,
) -> Result<Option<String>, AgentError> {
    let cwd = std::env::current_dir()?;
    let (rpc, _rx) = spawn(provider, binary, &cwd, None, &[])?;
    let result = initialize(&rpc, &json!({}), timeout);
    rpc.shutdown();
    result.map(|response| {
        response
            .pointer("/agentInfo/version")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
    })
}

pub(super) fn initialize(
    rpc: &JsonRpcProcess,
    client_capabilities: &Value,
    timeout: Duration,
) -> Result<Value, AgentError> {
    rpc.call(
        "initialize",
        &json!({
            "protocolVersion": 1,
            "clientInfo": {
                "name": "CresoEdit",
                "version": env!("CARGO_PKG_VERSION"),
            },
            "clientCapabilities": client_capabilities
        }),
        timeout,
    )
}

#[cfg(test)]
mod tests {
    use super::acp_launch_args;
    use crate::ProviderId;

    #[test]
    fn launches_each_acp_provider_with_its_entry_point() {
        assert_eq!(acp_launch_args(ProviderId::Copilot), ["--acp", "--stdio"]);
        assert_eq!(acp_launch_args(ProviderId::Qwen), ["--acp"]);
        assert_eq!(acp_launch_args(ProviderId::Grok), ["agent", "stdio"]);
        assert_eq!(acp_launch_args(ProviderId::Cursor), ["acp"]);
        assert_eq!(acp_launch_args(ProviderId::Pi), [] as [&str; 0]);
    }
}
