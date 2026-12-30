//! The connection between the chat manager and the programs that use it.
//!
//! The chat manager is a program without a window that runs the chats of one user. This crate
//! finds it, starts it exactly once, connects to it, and ends it; what is said over the
//! connection is up to the caller.
//!
//! # Files
//!
//! Everything is in one folder only the user can open ([`Place`]):
//!
//! - `manager.lock`: held by the manager for as long as it runs. The system releases it when the
//!   process ends or crashes, so a file left behind never blocks the next start.
//! - `start.lock`: held by the client that is starting a manager or taking over from an older
//!   one. Everybody else waits for the manager that comes out of it.
//! - `manager.sock`: the socket (Windows: `manager.pipe` with the random name of the pipe).
//! - `programs`: the programs the manager started, to end them if it could not do so itself.
//!
//! # Life of a manager
//!
//! A client that finds nobody takes `start.lock` and starts its own program with
//! [`MANAGER_CLI_ARG`]. That process leaves the terminal ([`manager_requested`]) and calls
//! [`serve`], which returns once nobody is connected and nothing is left to do, once a newer
//! client took over ([`Connector::hand_over`]), or once the manager continues as a new version of
//! its program (`change.rs`). A client that connects in the moment the manager
//! ends has not been greeted yet: it notices and starts over.
//!
//! # Messages
//!
//! Every message is its length (four bytes, big endian) and then JSON; see `wire.rs`. The first
//! one in each direction is the [`Greeting`]. It, the request to hand over, and the answer to it
//! keep their form in every version, so that programs of any two versions can tell who needs the
//! update. Unknown messages and fields are ignored.
//!
//! Nothing here polls while a connection is idle. Short pauses only happen while a manager starts.

#[cfg(unix)]
mod change;
#[cfg(windows)]
#[path = "change/windows.rs"]
mod change;
mod children;
mod client;
mod connect;
mod connection;
mod endpoint;
mod greeting;
mod handover;
mod inbox;
mod jobs;
mod outbox;
mod place;
mod program;
mod server;
#[cfg(unix)]
mod session;
mod signals;
mod start;
#[cfg(unix)]
mod successor;
mod wire;

pub use children::{Children, Program, Tied, computer_start};
pub use client::{Client, ClientEvent, Closed};
pub use connect::{ConnectError, Connector};
pub use greeting::{Greeting, PROTOCOL};
pub use handover::{Handover, HandoverEvent};
pub use inbox::Message;
pub use jobs::{Ending, MayEnd, StayGuard, Work, WorkGuard, WorkReport};
pub use outbox::{SendError, Sender};
pub use place::Place;
pub use program::own as own_program;
pub use server::{Ended, Left, Manager, Options, Peer, ServeError, Service, serve};
pub use start::{Launch, MANAGER_CLI_ARG, manager_requested};
pub use wire::{MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS, MAX_MESSAGE_BYTES, WireError};
