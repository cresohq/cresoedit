//! Settings of the desktop that decide what phones may do. Phones hear when one changes.

use std::sync::atomic::{AtomicBool, Ordering};

use super::RemoteBridge;
use crate::protocol::ServerEvent;

/// The settings, each as the desktop last sent it.
#[derive(Debug)]
pub(super) struct HostSettings {
    allow_approvals: AtomicBool,
    /// Planned messages (Settings → Agents).
    planned_messages: AtomicBool,
    /// Read replies aloud.
    read_aloud: AtomicBool,
    /// File menu on @ (Settings → Agents).
    file_mentions: AtomicBool,
}

impl HostSettings {
    pub(super) const fn new(allow_approvals: bool) -> Self {
        Self {
            allow_approvals: AtomicBool::new(allow_approvals),
            planned_messages: AtomicBool::new(true),
            read_aloud: AtomicBool::new(false),
            file_mentions: AtomicBool::new(true),
        }
    }
}

impl RemoteBridge {
    /// Returns whether remote permission/plan approvals are currently enabled.
    #[must_use]
    pub fn allow_approvals(&self) -> bool {
        self.inner.settings.allow_approvals.load(Ordering::Relaxed)
    }

    /// Updates whether remote permission/plan approvals are allowed and notifies clients.
    pub fn set_allow_approvals(&self, allow: bool) {
        self.change_setting(&self.inner.settings.allow_approvals, allow);
    }

    /// Returns whether the host allows planning prompts for later.
    #[must_use]
    pub fn planned_messages_enabled(&self) -> bool {
        self.inner.settings.planned_messages.load(Ordering::Relaxed)
    }

    /// Mirrors the host's Planned messages setting and notifies clients when it changes.
    pub fn set_planned_messages_enabled(&self, enabled: bool) {
        self.change_setting(&self.inner.settings.planned_messages, enabled);
    }

    /// Returns whether phones can have chat replies read aloud. The editor speaks, so not without
    /// one.
    #[must_use]
    pub fn read_aloud_enabled(&self) -> bool {
        self.inner.settings.read_aloud.load(Ordering::Relaxed) && self.is_editor_open()
    }

    /// Mirrors the host's Read replies aloud setting and notifies clients when it changes.
    pub fn set_read_aloud_enabled(&self, enabled: bool) {
        self.change_setting(&self.inner.settings.read_aloud, enabled);
    }

    /// Returns whether files of the project can be picked for a message.
    #[must_use]
    pub fn file_mentions_enabled(&self) -> bool {
        self.inner.settings.file_mentions.load(Ordering::Relaxed)
    }

    /// Mirrors the host's setting for the file menu on `@` and notifies clients when it changes.
    pub fn set_file_mentions_enabled(&self, enabled: bool) {
        self.change_setting(&self.inner.settings.file_mentions, enabled);
    }

    fn change_setting(&self, setting: &AtomicBool, value: bool) {
        if setting.swap(value, Ordering::Relaxed) != value {
            self.broadcast_host_settings();
        }
    }

    pub(super) fn broadcast_host_settings(&self) {
        self.broadcast(ServerEvent::HostSettingsUpdated {
            allow_approvals: self.allow_approvals(),
            planned_messages: self.planned_messages_enabled(),
            read_aloud: self.read_aloud_enabled(),
            file_mentions: self.file_mentions_enabled(),
        });
    }
}
