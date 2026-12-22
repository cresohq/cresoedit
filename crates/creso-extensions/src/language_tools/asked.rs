//! A request that was sent and whose answer somebody still waits for. Sending never blocks, so
//! the caller can keep the order of its messages and wait elsewhere: an extension that defers
//! its answers then serves several requests at once.

use serde_json::Value;

use crate::ExtensionError;
use crate::session::PendingCall;

type Finish<T> = Box<dyn FnOnce(Value) -> Result<T, ExtensionError> + Send>;

/// The answer to a request, once it arrives. Dropping it cancels the request.
pub struct Asked<T>(Inner<T>);

enum Inner<T> {
    /// Known without asking.
    Ready(T),
    Sent(PendingCall, Finish<T>),
}

impl<T> Asked<T> {
    pub(super) const fn ready(value: T) -> Self {
        Self(Inner::Ready(value))
    }

    pub(super) fn sent(
        call: PendingCall,
        finish: impl FnOnce(Value) -> Result<T, ExtensionError> + Send + 'static,
    ) -> Self {
        Self(Inner::Sent(call, Box::new(finish)))
    }

    /// Waits for the answer until the request's deadline. Blocks.
    ///
    /// # Errors
    /// Fails on timeouts, error answers, invalid answers and a stopped session.
    pub fn wait(self) -> Result<T, ExtensionError> {
        match self.0 {
            Inner::Ready(value) => Ok(value),
            Inner::Sent(call, finish) => finish(call.wait()?),
        }
    }

    /// Like [`Self::wait`], but cancels the request once `keep_waiting` returns `false`.
    ///
    /// # Errors
    /// Like [`Self::wait`], and [`ExtensionError::Cancelled`] when `keep_waiting` gave up.
    pub fn wait_while(self, keep_waiting: impl Fn() -> bool) -> Result<T, ExtensionError> {
        match self.0 {
            Inner::Ready(value) => Ok(value),
            Inner::Sent(call, finish) => finish(call.wait_while(keep_waiting)?),
        }
    }
}

impl<T> std::fmt::Debug for Asked<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Asked")
    }
}
