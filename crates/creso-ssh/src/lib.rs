//! Remote projects over SSH: connections, remote paths, and file, search, and process
//! operations on a host.
//!
//! CresoEdit drives the system's OpenSSH client, so `~/.ssh/config`, keys, `ssh-agent`, jump
//! hosts, and `known_hosts` verification behave exactly as in a terminal. Passwords and host key
//! questions are answered in the window ([`askpass`]) and never written to disk. All operations block;
//! call them off the UI thread.
//!
//! No UI dependencies.

pub mod askpass;
pub mod config;
mod connection;
mod control;
mod error;
pub mod fs;
pub mod helper;
mod host_info;
pub mod ops;
pub mod path;
pub mod quote;
pub mod registry;
mod runner;
pub mod search;

pub use connection::{Connection, SessionPermit, SharedConnection};
pub use control::CONFIG_ENV;
#[cfg(unix)]
pub use control::place_sockets_with;
pub use error::SshError;
pub use host_info::HostInfo;
pub use path::{RemotePath, display, encode, host_of, is_remote};
pub use runner::{LocalShell, RunOutput, Runner, run_command};
