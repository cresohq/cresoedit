//! Identity of a background task whose output can be followed.

/// One background task of one agent chat.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FollowKey {
    pub chat: u64,
    pub task_id: String,
}
