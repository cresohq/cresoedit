//! What can go wrong between the test host and an extension.

use std::error::Error;
use std::fmt;
use std::io;

/// Why an exchange with the extension failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum TestError {
    /// The program could not be started, or a file could not be read or written.
    Io(io::Error),
    /// The extension answered with an error message.
    Extension(String),
    /// The extension cancelled a request nobody cancelled.
    Cancelled,
    /// The process ended before it answered.
    Stopped,
    /// No answer arrived in time.
    Timeout,
    /// The answer breaks a rule of the protocol. CresoEdit would refuse it.
    Protocol(String),
    /// CresoEdit would not save here: the restored edits no longer belong to the file on disk.
    Conflict,
}

impl TestError {
    pub(super) fn protocol(rule: impl Into<String>) -> Self {
        Self::Protocol(rule.into())
    }
}

impl fmt::Display for TestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "I/O error: {error}"),
            Self::Extension(message) => write!(f, "The extension reported: {message}"),
            Self::Cancelled => f.write_str("The extension cancelled the request"),
            Self::Stopped => f.write_str("The extension's process ended"),
            Self::Timeout => f.write_str("The extension did not answer in time"),
            Self::Protocol(rule) => write!(f, "The extension broke the protocol: {rule}"),
            Self::Conflict => f.write_str("The file on disk is not the one the edits belong to"),
        }
    }
}

impl Error for TestError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for TestError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for TestError {
    fn from(error: serde_json::Error) -> Self {
        Self::Protocol(format!("unexpected JSON: {error}"))
    }
}
