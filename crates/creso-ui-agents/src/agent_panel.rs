//! Shared state and event reduction for agent sessions.
pub mod account_menu;
pub mod events;
pub mod state;

pub(crate) use events::{
    Effect, TurnOutcome, event_session_id, is_cancel_reason, mark_exited, reduce_agent_event,
};
pub(crate) use state::{AgentSessionState, CliTaskProgress, DormantChoice};
