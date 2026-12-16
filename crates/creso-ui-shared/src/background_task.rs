//! Identity of a background task whose output can be followed.

use creso_agents::LocalSessionId;

/// One background task of one agent chat.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FollowKey {
    pub local_id: LocalSessionId,
    pub task_id: String,
}
