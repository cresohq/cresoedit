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
) -> Result<(JsonRpcProcess, Receiver<IncomingRpc>), AgentError> {
    let env = AgentProfilesConfig::env_overrides_for_profile(profile);
    JsonRpcProcess::spawn(binary, acp_launch_args(provider), cwd, &env)
}

const fn acp_launch_args(provider: ProviderId) -> &'static [&'static str] {
    match provider {
        ProviderId::Claude => &[],
        _ => &["acp"],
    }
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
