//! Device session payloads: `GET /api/v1/me` and pairing.

use serde::{Deserialize, Serialize};

use super::{ConnectDto, HostThemeDto};
use crate::auth::DeviceKind;

/// Response returned by `GET /api/v1/me`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags of the public API, one JSON field each"
)]
pub struct MeResponse {
    /// Protocol version (`1`).
    pub api_version: u32,
    /// Authenticated device ID.
    pub device_id: String,
    /// Authenticated device display label.
    pub device_label: String,
    /// Whether remote permission/plan approvals are permitted by host settings.
    pub allow_approvals: bool,
    /// Whether the host's Planned messages setting allows planning prompts for later.
    pub planned_messages: bool,
    /// Host machine display name.
    pub host_name: String,
    /// Colors of the desktop's theme (absent until the desktop sent them, or on older hosts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_theme: Option<HostThemeDto>,
    /// Whether the host serves `/api/v1/usage` (absent on older hosts).
    #[serde(default)]
    pub account_usage: bool,
    /// Whether routines can be created, edited, and run remotely (absent on older hosts).
    #[serde(default)]
    pub manage_routines: bool,
    /// Longest title of a chat in Unicode scalars. Its presence says that chats can be renamed
    /// (absent on older hosts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_chat_title_chars: Option<usize>,
    /// Whether the host serves Live calls that belong to no chat, as CresoEdit up to 4.6 did.
    /// Always `false`, so that apps up to 1.1.0 do not offer them.
    #[serde(default)]
    pub live: bool,
    /// Whether a chat can be talked to at `/api/v1/live` (absent on older hosts).
    #[serde(default)]
    pub chat_live: bool,
    /// Whether chat replies can be read aloud (the host's setting; absent on older hosts).
    #[serde(default)]
    pub read_aloud: bool,
    /// Whether the host writes down recordings at `/api/v1/dictation` (absent on older hosts). What
    /// it still needs for that, such as a Whisper model, the request says.
    #[serde(default)]
    pub dictation: bool,
    /// Longest recording in seconds the host writes down at once (absent on older hosts, which take
    /// 310).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dictation_seconds: Option<usize>,
    /// Whether the host searches chats at `/api/v1/workspaces/{id}/search` (absent on older hosts).
    #[serde(default)]
    pub chat_search: bool,
    /// Whether the host lists the commands and skills of a chat, and takes skills with a message
    /// (absent on older hosts).
    #[serde(default)]
    pub prompt_commands: bool,
    /// Whether files of a project can be picked for a message (the host's setting; absent on older
    /// hosts).
    #[serde(default)]
    pub file_mentions: bool,
    /// IANA name of the host's time zone, which routines run in (absent on older hosts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    /// Seconds the host's clock is ahead of UTC now, for when `time_zone` is absent or unknown to
    /// the client (absent on older hosts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_offset_secs: Option<i32>,
    /// Notifications of the phone app while it is closed (absent on hosts without them).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notifications: Option<NotificationsDto>,
    /// Names this computer for good (absent on older hosts). Two computers may have the same name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
    /// Present while this phone may bring other devices along: it was paired with a code while
    /// automatic connections were on, and they still are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect: Option<ConnectDto>,
}

/// What the host knows about the notifications of the phone that asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationsDto {
    /// The host has an address of this phone. It drops one that Google or Apple does not know any
    /// more; an app that wants notifications then registers again.
    pub on: bool,
}

/// Response of `GET /api/v1/notifications`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationKeyResponse {
    /// The public key an Android phone registers with at Google.
    pub google_key: String,
}

/// Request payload for `POST /api/v1/pair`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairRequest {
    /// Short-lived one-time pairing code displayed in CresoEdit, or the ticket of an introduction.
    pub code: String,
    /// Optional friendly device name (e.g. `"Pixel 9"`).
    pub device_label: Option<String>,
    /// Names the program that pairs for good, so that it is listed once. Older apps do not send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    /// What pairs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<DeviceKind>,
}

/// Response payload for `POST /api/v1/pair`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairResponse {
    /// Newly issued device ID.
    pub device_id: String,
    /// Stored device display label.
    pub device_label: String,
    /// Raw bearer token.
    pub token: String,
    /// Names this computer for good (absent on older hosts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
    /// Whether the device may bring other devices along (absent on older hosts).
    #[serde(default)]
    pub connects: bool,
}
