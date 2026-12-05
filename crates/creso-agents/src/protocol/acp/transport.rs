use std::path::Path;
use std::time::Duration;

use async_channel::Receiver;
use serde_json::{Value, json};

use crate::protocol::jsonrpc::{IncomingRpc, JsonRpcProcess};
use crate::{AccountProfile, AgentError, AgentProfilesConfig, ProviderId};

pub(super) fn spawn(
    provider: ProviderId,
    binary: &Path,
    cwd: &Path,
    profile: Option<&AccountProfile>,
    extra_env: &[(String, String)],
) -> Result<(JsonRpcProcess, Receiver<IncomingRpc>), AgentError> {
    let mut env = AgentProfilesConfig::env_overrides_for_profile(profile);
    env.extend_from_slice(extra_env);
    JsonRpcProcess::spawn(binary, acp_launch_args(provider), cwd, &env)
}

const fn acp_launch_args(provider: ProviderId) -> &'static [&'static str] {
    match provider {
        ProviderId::Claude | ProviderId::Pi => &[],
        _ => &["acp"],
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
