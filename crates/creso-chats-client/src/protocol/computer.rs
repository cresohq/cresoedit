//! What two computers say to each other when a program on one shows the chats of the other.
//!
//! They speak the messages of this module's parent, inside [`FromComputer`] and [`ToComputer`].
//! Those change with every version, so both sides first name the number of their protocol, in a
//! form that stays the same for ever ([`SpokenVersion`]). With different numbers nothing else is
//! said.

use std::cmp::Ordering;
use std::path::PathBuf;
use std::sync::Arc;

use creso_agents::AgentProfilesConfig;
use creso_core::agent_delegation::AgentDelegationSettings;
use creso_remote::{PilotStatusDto, RoutineDto};
use serde::{Deserialize, Serialize};

use super::{Batch, ToLogic};

/// Counts up with every change of what goes over the connection: commands, answers, changes, and
/// everything in them. A test compares it with the saved examples.
pub const COMPUTER_PROTOCOL: u32 = 10;

/// Which messages a side speaks. This never changes, because it is read before anything is known
/// about the other side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpokenVersion {
    /// [`COMPUTER_PROTOCOL`]
    pub protocol: u32,
    /// Release of the program, such as `4.7.0`, for the reader.
    pub release: String,
}

/// How the two fit together, seen from this side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Versions {
    Same,
    /// This program needs the update.
    ThisIsOlder,
    /// The other computer needs the update.
    OtherIsOlder,
}

impl SpokenVersion {
    /// What this program speaks.
    #[must_use]
    pub fn own() -> Self {
        Self {
            protocol: COMPUTER_PROTOCOL,
            release: String::from(env!("CARGO_PKG_VERSION")),
        }
    }

    /// Reads the version from the first message of the other side, whatever else is in it. `None`
    /// when it is no such message.
    #[must_use]
    pub fn read(message: &str) -> Option<Self> {
        #[derive(Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum First {
            Enter(SpokenVersion),
            Welcome(SpokenVersion),
        }
        let first = serde_json::from_str(message).inspect_err(
            |error| tracing::warn!(%error, "Another computer speaks unknown messages"),
        );
        match first.ok()? {
            First::Enter(version) | First::Welcome(version) => Some(version),
        }
    }

    /// Compares this with what the other side speaks.
    #[must_use]
    pub fn fits(&self, other: &Self) -> Versions {
        match self.protocol.cmp(&other.protocol) {
            Ordering::Equal => Versions::Same,
            Ordering::Less => Versions::ThisIsOlder,
            Ordering::Greater => Versions::OtherIsOlder,
        }
    }
}

/// The first message of the computer that connects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enters {
    #[serde(flatten)]
    pub version: SpokenVersion,
    /// Names what this program did so far. With the same name it goes on after a lost connection.
    pub session: String,
    /// The number of the last batch it has.
    pub got: u64,
    /// The requests it sent and has no answer to.
    pub unanswered: Vec<u64>,
}

/// The answer to [`Enters`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    #[serde(flatten)]
    pub version: SpokenVersion,
    /// The session goes on, and this is the last message that arrived ([`FromComputer::Says`]).
    /// `None`: it is not known, or not any more, and everything starts anew.
    pub heard: Option<u64>,
    /// Without the session: which of the unanswered requests were done nevertheless.
    pub done: Vec<u64>,
}

/// What the computer that connects says.
#[expect(
    clippy::large_enum_variant,
    reason = "nearly everything it says is a request"
)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FromComputer {
    /// The first message.
    Enter(Enters),
    Says {
        /// Counts up within a session. A message that is sent again keeps its number.
        n: u64,
        says: ToLogic,
    },
    /// It leaves and does not come back with this session.
    Leaves,
}

/// What the computer that runs the chats says.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToComputer {
    /// The first message.
    Welcome(Welcome),
    Changes(Batch),
}

/// What a program on another computer needs to know about the one that runs the chats. Keys,
/// folders of accounts, and projects that are not available are never in it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AboutComputer {
    /// Its name.
    pub name: String,
    /// It takes answers to permission requests and plans, and lets work start that needs none.
    pub allow_approvals: bool,
    /// Messages can be sent at a later time.
    pub planned_messages: bool,
    /// Whether and to which agents a chat may delegate.
    pub delegation: AgentDelegationSettings,
    /// An editor is open there. Without one there is no Creso Pilot, and no routine runs.
    pub editor_open: bool,
    /// Such as `Europe/Berlin`.
    pub time_zone: Option<String>,
    /// How many seconds its clock is ahead of UTC.
    pub utc_offset_secs: i32,
    /// Its accounts and preferences.
    pub profiles: Arc<AgentProfilesConfig>,
    /// The projects it makes available.
    pub projects: Vec<AwayProject>,
}

/// A project of another computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AwayProject {
    pub path: PathBuf,
    /// The name of its folder.
    pub name: String,
    /// `None` while Creso Pilot was not used there.
    pub pilot: Option<Arc<PilotStatusDto>>,
    /// `None` while routines are off.
    pub routines: Option<Arc<Vec<RoutineDto>>>,
}

#[cfg(test)]
mod tests {
    use super::{Enters, FromComputer, SpokenVersion, ToComputer, Versions, Welcome};

    #[test]
    fn the_version_is_read_from_messages_of_any_version() -> Result<(), serde_json::Error> {
        let version = SpokenVersion::own();
        let enters = FromComputer::Enter(Enters {
            version: version.clone(),
            session: "s".into(),
            got: 3,
            unanswered: vec![4],
        });
        let welcome = ToComputer::Welcome(Welcome {
            version: version.clone(),
            heard: None,
            done: Vec::new(),
        });
        for message in [
            serde_json::to_string(&enters)?,
            serde_json::to_string(&welcome)?,
        ] {
            assert_eq!(SpokenVersion::read(&message).as_ref(), Some(&version));
        }
        let newer = r#"{"welcome":{"protocol":99,"release":"9.0.0","something":{"new":1}}}"#;
        let newer = SpokenVersion::read(newer);
        assert_eq!(
            newer.as_ref().map(|newer| version.fits(newer)),
            Some(Versions::ThisIsOlder)
        );
        assert_eq!(
            newer.map(|newer| newer.fits(&version)),
            Some(Versions::OtherIsOlder)
        );
        for other in ["", "{}", r#"{"welcome":{}}"#, "<html>"] {
            assert_eq!(SpokenVersion::read(other), None, "{other}");
        }
        Ok(())
    }
}
