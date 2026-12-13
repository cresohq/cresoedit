//! Remote projects over SSH: the Connect to SSH Host dialog and its pure parts.
//!
//! Nothing here runs for local projects. The dialog exists only while it is open; the
//! connection itself lives in [`creso_ssh`].

mod dialog;
mod target;
mod view;

pub(crate) use dialog::{SshConnectDialog, SshConnectEvent};
pub(crate) use target::fields_for_root;
