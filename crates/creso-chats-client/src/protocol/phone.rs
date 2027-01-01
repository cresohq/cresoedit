//! What the editor and the chat manager tell each other about the Remote Companion, which the
//! manager serves.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use creso_core::RemoteAccessConfig;
use creso_core::clock::unix_secs;
use creso_remote::{HostThemeDto, PairedDeviceInfo, RemoteServerStatus, SmartStatus};
use serde::{Deserialize, Serialize};

/// How the editor looks, so that the phone can look the same.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneLook {
    /// Always empty. A chat manager of 5.0.0 that still runs after an update does not understand
    /// the message without it.
    #[serde(default)]
    pub icon: String,
    pub theme: Option<Arc<HostThemeDto>>,
    /// Every installed theme. Empty while the Companion is off.
    pub themes: Arc<Vec<HostThemeDto>>,
}

/// What the settings show.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneStatus {
    pub server: RemoteServerStatus,
    pub devices: Vec<PairedDeviceInfo>,
    pub pairing: Option<PhonePairing>,
    /// Counts up when the manager changed the list of other computers.
    #[serde(default)]
    pub computers: u64,
    /// Smart Connect, while it is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smart: Option<SmartStatus>,
}

impl PhoneStatus {
    /// What there is without a chat manager.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            server: RemoteServerStatus::Stopped,
            devices: Vec::new(),
            pairing: None,
            computers: 0,
            smart: None,
        }
    }

    /// Whether this computer's chat manager serves the phones.
    #[must_use]
    pub const fn is_serving(&self) -> bool {
        matches!(self.server, RemoteServerStatus::Running { .. })
    }

    /// Whether a phone looks at the chats right now.
    #[must_use]
    pub const fn has_phones(&self) -> bool {
        matches!(self.server, RemoteServerStatus::Running { connected_clients, .. } if connected_clients > 0)
    }
}

/// A code a new phone may pair with.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhonePairing {
    pub code: String,
    /// Unix time.
    pub expires_at_secs: u64,
    /// The whole invitation of Smart Connect, which has the code as well.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invitation: Option<String>,
}

impl PhonePairing {
    #[must_use]
    pub fn remaining_secs(&self) -> u64 {
        self.expires_at_secs.saturating_sub(unix_secs())
    }
}

impl fmt::Debug for PhonePairing {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PhonePairing")
            .field("expires_at_secs", &self.expires_at_secs)
            .finish_non_exhaustive()
    }
}

/// Something the user does in the settings of the Companion, or with `cresocli remote`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhoneCommand {
    /// Read the paired devices, which are not known while the Companion was never on.
    Look,
    Restart,
    StartPairing,
    CancelPairing,
    Revoke {
        device_id: String,
    },
    RevokeAll,
    /// The computer `host_id` is not in the list of other computers any more, so it is no paired
    /// device either. `blocks` keeps it away until the user scans it again.
    RemoveComputer {
        host_id: String,
        blocks: bool,
    },
    /// The user turned the Companion on or off in a terminal and it says so in the settings
    /// file. An open editor follows the file by itself, and its settings win.
    Follow {
        remote: Box<RemoteAccessConfig>,
        /// The projects this computer knows, which phones may see from now on.
        projects: Vec<PathBuf>,
    },
}
