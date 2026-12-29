//! The socket (Unix) or named pipe (Windows) the manager listens on.
//!
//! Both sides check that the other one belongs to the same user: on Unix by asking the system who
//! is connected, on Windows through the access rules of the pipe and its name, which only this
//! user can read.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub(crate) use unix::{Endpoint, Stream, connect, same_user};
#[cfg(windows)]
pub(crate) use windows::{Endpoint, Stream, connect, same_user};

/// What a client finds.
#[derive(Debug)]
pub(crate) enum Found {
    Manager(Stream),
    /// Nobody listens.
    Nobody,
    /// Somebody listens but has too many callers at the moment.
    Busy,
}
