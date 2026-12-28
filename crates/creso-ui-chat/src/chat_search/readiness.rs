//! Whether a chat search can read the chats of the panel's project yet.

use creso_ui_agents::agent_registry::runtime::StoreLoadState;

/// What a search run finds when its typing pause ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Readiness {
    /// The panel shows no project: nothing to search.
    NoProject,
    /// The project's chat store is still being read. Searching now would miss its saved
    /// chats; the search runs again once the store has loaded.
    Loading,
    /// The chats are there to search.
    Ready,
}

impl Readiness {
    /// `load_state` is the attached project's store state, `None` without an attached project.
    pub(super) const fn of(load_state: Option<StoreLoadState>) -> Self {
        match load_state {
            None => Self::NoProject,
            // Attaching starts the load in the same step, so an unloaded store is about to load.
            Some(StoreLoadState::Unloaded | StoreLoadState::Loading) => Self::Loading,
            Some(StoreLoadState::Loaded) => Self::Ready,
        }
    }
}

#[cfg(test)]
mod tests {
    use creso_ui_agents::agent_registry::runtime::StoreLoadState;

    use super::Readiness;

    #[test]
    fn search_waits_for_a_store_that_is_still_loading() {
        assert_eq!(Readiness::of(None), Readiness::NoProject);
        assert_eq!(
            Readiness::of(Some(StoreLoadState::Unloaded)),
            Readiness::Loading
        );
        assert_eq!(
            Readiness::of(Some(StoreLoadState::Loading)),
            Readiness::Loading
        );
        assert_eq!(
            Readiness::of(Some(StoreLoadState::Loaded)),
            Readiness::Ready
        );
    }
}
