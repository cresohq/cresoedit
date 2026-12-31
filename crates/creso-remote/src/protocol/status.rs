//! What the server says about itself.

use serde::{Deserialize, Serialize};

/// High-level runtime status of the local remote companion server.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteServerStatus {
    /// Server is disabled and not listening on any socket.
    #[default]
    Stopped,
    /// Server is listening and accepting authenticated companion connections.
    Running {
        /// Actual bound socket address (e.g. `0.0.0.0:4789` or `127.0.0.1:4789`).
        bound_addr: String,
        /// Recommended base URL for the QR code (`public_url` if set, otherwise detected LAN/local URL).
        access_url: String,
        /// Number of currently active WebSocket clients.
        connected_clients: usize,
    },
    /// Another CresoEdit process serves the configured port; this one takes over when it quits.
    Standby,
    /// Server failed to start (e.g. port already bound by another process).
    Failed(String),
}
