//! Agent Client Protocol (ACP) adapter over JSON-RPC 2.0 stdio.
//!
//! Drives agent CLIs through their ACP entry points.

mod commands;
mod mapping;
mod plan;
mod session;
mod transport;

pub(crate) use session::{list_acp_sessions_once, run_acp_session};
pub(crate) use transport::probe_acp_version;
