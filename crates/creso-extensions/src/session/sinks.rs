//! Where a session hands messages that answer no request. Every sink runs on the session's
//! reader thread, so it must return quickly.

use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;

use super::Handle;

/// Callback for [`creso_extension_api::session::ExtensionMessage::Refresh`].
#[derive(Clone)]
pub struct RefreshSink(Arc<dyn Fn(&str) + Send + Sync>);

impl RefreshSink {
    /// Wraps `notify`, which receives the view id.
    pub fn new(notify: impl Fn(&str) + Send + Sync + 'static) -> Self {
        Self(Arc::new(notify))
    }

    pub(crate) fn notify(&self, view: &str) {
        (self.0)(view);
    }
}

impl std::fmt::Debug for RefreshSink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("RefreshSink")
    }
}

/// Something the extension reported without a request
/// ([`creso_extension_api::session::ExtensionMessage::Notify`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    /// The session that sent it ([`super::Session::serial`]).
    pub session: u64,
    /// What is reported; also the negotiated capability that allows it.
    pub method: String,
    /// Resource it refers to; it may be closed already.
    pub handle: Option<Handle>,
    /// Version of that resource it was made from.
    pub revision: Option<u64>,
    /// Method-specific content.
    pub params: Value,
}

/// Callback for [`Notification`]s.
#[derive(Clone)]
pub struct NotifySink(Arc<dyn Fn(Notification) + Send + Sync>);

impl NotifySink {
    /// Wraps `notify`.
    pub fn new(notify: impl Fn(Notification) + Send + Sync + 'static) -> Self {
        Self(Arc::new(notify))
    }

    pub(super) fn notify(&self, notification: Notification) {
        (self.0)(notification);
    }
}

impl std::fmt::Debug for NotifySink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("NotifySink")
    }
}

/// The sinks of one session. A newer sink replaces an earlier one.
#[derive(Debug, Default)]
pub(super) struct Sinks {
    refresh: Mutex<Option<RefreshSink>>,
    notify: Mutex<Option<NotifySink>>,
}

impl Sinks {
    pub(super) fn set_refresh(&self, sink: RefreshSink) {
        *self.refresh.lock().unwrap_or_else(PoisonError::into_inner) = Some(sink);
    }

    pub(super) fn set_notify(&self, sink: NotifySink) {
        *self.notify.lock().unwrap_or_else(PoisonError::into_inner) = Some(sink);
    }

    // The locks are released before a sink runs.
    pub(super) fn refresh(&self, view: &str) {
        let sink = self
            .refresh
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(sink) = sink {
            sink.notify(view);
        }
    }

    pub(super) fn notify(&self, notification: Notification) {
        let sink = self
            .notify
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(sink) = sink {
            sink.notify(notification);
        }
    }
}
