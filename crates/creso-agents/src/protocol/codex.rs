//! `OpenAI` Codex App-Server adapter (`codex app-server`) over JSON-RPC 2.0 stdio.
//!
//! Speaks natively to the official Codex app-server protocol (`initialize`, `model/list`,
//! `thread/*`, `turn/*`, `account/read`, `account/rateLimits/read`, and bidirectional approvals).

mod background;
mod mapping;
mod models;
mod rate_limits;
mod reset_credits;
mod session;
mod subagents;
mod transport;

pub(crate) use models::probe_codex_models;
pub use reset_credits::{new_idempotency_key, read_codex_rate_limits, redeem_codex_reset_credit};
pub(crate) use session::run_codex_session;
pub(crate) use session::{probe_codex_account_once, probe_codex_sign_in};
