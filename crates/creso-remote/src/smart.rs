//! What the settings and the logic know about Smart Connect, also where it is
//! not compiled in. `server/smart.rs` does it (feature `smart-connect`).

use serde::{Deserialize, Serialize};

/// Whether this program has Smart Connect. Without it, it shows nothing of it and never contacts a
/// relay.
pub const SMART_CONNECT: bool = cfg!(feature = "smart-connect");

/// How Smart Connect is on this computer, while it is on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartStatus {
    /// The public identity of this computer. Empty while there is none.
    pub computer: String,
    pub relay: SmartRelay,
}

/// How the relay is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmartRelay {
    /// What the settings name is no address of a relay.
    Invalid,
    Connecting,
    Connected,
    /// It does not answer, or refuses this computer. It is tried again later.
    NotReachable,
    /// Smart Connect does not run. Has what the system says.
    Failed(String),
}
