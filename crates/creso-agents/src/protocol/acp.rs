//! Agent Client Protocol (ACP) adapter over JSON-RPC 2.0 stdio.
//!
//! Drives agent CLIs through their ACP entry points.

mod announced_tools;
mod background;
mod commands;
mod mapping;
mod models;
mod plan;
mod session;
mod steering;
mod subagents;
mod suggestions;
mod transport;

pub(crate) use models::{probe_acp_models, probe_acp_readiness};
pub(crate) use session::run_acp_session;
pub(crate) use transport::probe_acp_version;
