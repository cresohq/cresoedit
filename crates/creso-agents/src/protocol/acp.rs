//! Agent Client Protocol (ACP) adapter over JSON-RPC 2.0 stdio.
//!
//! Drives Antigravity, Cursor, and Claude Code through their ACP entry points.

mod mapping;
mod session;
mod transport;

pub(crate) use session::{list_acp_sessions_once, run_acp_session};
