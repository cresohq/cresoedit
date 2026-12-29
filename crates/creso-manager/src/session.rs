//! Whether the user is still signed in.
//!
//! The manager leaves the session it was started from, so the system does not end it with it.

#[cfg(target_os = "linux")]
#[path = "session/linux.rs"]
mod sys;
#[cfg(target_os = "macos")]
#[path = "session/macos.rs"]
mod sys;

pub(crate) use sys::Session;
