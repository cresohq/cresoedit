//! Notifications for phones whose app is closed.
//!
//! The computer encrypts each one for the phone and hands it to our push server (`push/` in the
//! repository), which passes it to Google or Apple. All of them see an address, a size, and a
//! time, never what it says.
//!
//! Without a phone that wants notifications nothing here runs: no snapshot is compared and
//! nothing is sent.

pub(crate) mod message;
pub(crate) mod send;
#[cfg(test)]
mod tests;

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::pilot::{HINT_ISSUE_DONE, HINT_NO_PROVIDER};

/// The system that delivers to the phone. The names are the ones of our push server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PushSystem {
    Android,
    Iphone,
    /// An iPhone with an app from Xcode, which Apple serves separately.
    IphoneDebug,
}

/// What the phone wants to hear about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one switch of the app's settings each"
)]
pub(crate) struct PushKinds {
    pub(crate) approvals: bool,
    pub(crate) errors: bool,
    pub(crate) finished: bool,
    pub(crate) pilot: bool,
}

/// Where the notifications of a phone go and what encrypts them. Both are secrets.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PushTarget {
    pub(crate) system: PushSystem,
    /// What Google or Apple calls the app on this phone.
    pub(crate) address: String,
    /// 32 random bytes of the phone, as unpadded base64url.
    pub(crate) key: String,
    pub(crate) kinds: PushKinds,
}

impl fmt::Debug for PushTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PushTarget")
            .field("system", &self.system)
            .field("kinds", &self.kinds)
            .finish_non_exhaustive()
    }
}

impl PushTarget {
    /// Whether our push server would take the address, and the key is one.
    pub(crate) fn is_valid(&self) -> bool {
        let base64url = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
        let address = match self.system {
            PushSystem::Android => self.address.split_once(':').is_some_and(|(app, rest)| {
                (8..=64).contains(&app.len())
                    && (80..=400).contains(&rest.len())
                    && app.chars().chain(rest.chars()).all(base64url)
            }),
            PushSystem::Iphone | PushSystem::IphoneDebug => {
                let hex = |c: char| matches!(c, '0'..='9' | 'a'..='f');
                (64..=200).contains(&self.address.len()) && self.address.chars().all(hex)
            }
        };
        address && message::Key::parse(&self.key).is_some()
    }
}

/// What a notification is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PushKind {
    Approval,
    Error,
    TurnCompleted,
    Pilot,
}

impl PushKind {
    /// The kind of a [`crate::ServerEvent::NotificationHint`].
    pub(crate) fn of_hint(kind: &str) -> Option<Self> {
        match kind {
            "approval" => Some(Self::Approval),
            "error" => Some(Self::Error),
            "turn_completed" => Some(Self::TurnCompleted),
            HINT_ISSUE_DONE | HINT_NO_PROVIDER => Some(Self::Pilot),
            _ => None,
        }
    }

    pub(crate) const fn is_wanted(self, kinds: PushKinds) -> bool {
        match self {
            Self::Approval => kinds.approvals,
            Self::Error => kinds.errors,
            Self::TurnCompleted => kinds.finished,
            Self::Pilot => kinds.pilot,
        }
    }
}

/// Something to tell the phones that do not show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushNotice {
    pub(crate) kind: PushKind,
    pub(crate) workspace_id: String,
    pub(crate) workspace_name: String,
    /// Empty for Creso Pilot, which has a screen of its own.
    pub(crate) chat_id: String,
    pub(crate) title: String,
    pub(crate) message: String,
    /// The folder of the project; `None` for Creso Pilot.
    pub(crate) project: Option<PathBuf>,
}

impl PushNotice {
    /// The chat it is about, by the folder of its project and its ID. Nobody has to be told about
    /// one that is on the screen of the computer.
    #[must_use]
    pub fn chat(&self) -> Option<(PathBuf, String)> {
        Some((self.project.clone()?, self.chat_id.clone()))
    }
}
