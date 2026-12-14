use std::path::Path;
use std::time::Duration;

use async_channel::Receiver;
use serde_json::json;

use crate::protocol::jsonrpc::{IncomingRpc, JsonRpcProcess};
use crate::{AccountProfile, AgentError, AgentProfilesConfig};

pub(super) fn spawn(
    binary: &Path,
    cwd: &Path,
    profile: Option<&AccountProfile>,
    extra_env: &[(String, String)],
) -> Result<(JsonRpcProcess, Receiver<IncomingRpc>), AgentError> {
    let env = AgentProfilesConfig::launch_env(profile, cwd, extra_env, None)?;
    JsonRpcProcess::spawn(binary, &["app-server"], cwd, &env)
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
