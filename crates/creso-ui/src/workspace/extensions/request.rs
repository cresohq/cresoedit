//! Which sidebar request an extension answer belongs to.

use creso_extensions::protocol::Action;

pub(super) enum ExtensionRequest {
    List {
        parent: Option<String>,
        searching: bool,
        page: u32,
    },
    Open(String),
}

impl ExtensionRequest {
    pub(super) fn from_action(action: &Action) -> Option<Self> {
        match action {
            Action::List {
                parent,
                query,
                page,
                ..
            } => Some(Self::List {
                parent: parent.clone(),
                searching: !query.is_empty(),
                page: *page,
            }),
            Action::Open { id, .. } => Some(Self::Open(id.clone())),
            // Saves, and actions of newer SDK versions.
            _ => None,
        }
    }
}
