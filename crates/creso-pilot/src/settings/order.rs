//! Order of the provider list: sorted by priority, list order only within a priority.
//!
//! The list is kept sorted (stable) by priority, so its order is the order providers are tried
//! in. Moving an entry only swaps it with a neighbor of the same priority; changing a priority
//! moves the entry to its new group.

use super::{PilotProvider, PilotSettings};

impl PilotSettings {
    /// Sorts the provider list by priority, keeping list order within a priority.
    pub fn sort_providers(&mut self) {
        self.providers.sort_by_key(|entry| entry.priority);
    }

    /// `true` when the entry at `index` can move one place up (`up`) or down: only next to an
    /// entry with the same priority.
    pub fn can_move_provider(&self, index: usize, up: bool) -> bool {
        let Some(entry) = self.providers.get(index) else {
            return false;
        };
        let neighbor = if up {
            index.checked_sub(1)
        } else {
            index.checked_add(1)
        };
        neighbor
            .and_then(|other| self.providers.get(other))
            .is_some_and(|other| other.priority == entry.priority)
    }

    /// Swaps the entry at `index` with its neighbor above (`up`) or below when both have the
    /// same priority. Returns whether it moved.
    pub fn move_provider(&mut self, index: usize, up: bool) -> bool {
        if !self.can_move_provider(index, up) {
            return false;
        }
        let other = if up {
            index.saturating_sub(1)
        } else {
            index.saturating_add(1)
        };
        self.providers.swap(index, other);
        true
    }

    /// Gives the entry at `index` a new priority and moves it into that group (after the
    /// entries that were above it, before the ones that were below). Returns its new index.
    pub fn set_provider_priority(&mut self, index: usize, priority: u8) -> Option<usize> {
        self.providers.get_mut(index)?.priority = priority;
        let mut tagged: Vec<(usize, PilotProvider)> = std::mem::take(&mut self.providers)
            .into_iter()
            .enumerate()
            .collect();
        tagged.sort_by_key(|(_, entry)| entry.priority);
        let new_index = tagged.iter().position(|(old, _)| *old == index);
        self.providers = tagged.into_iter().map(|(_, entry)| entry).collect();
        new_index
    }

    /// The provider tried first for `issue`: its override, else the highest-priority entry
    /// (list order on a tie).
    pub fn first_provider_for(&self, issue: u64) -> Option<PilotProvider> {
        self.providers_for(issue)
            .into_iter()
            .enumerate()
            .min_by_key(|(index, entry)| (entry.priority, *index))
            .map(|(_, entry)| entry)
    }
}

#[cfg(test)]
mod tests {
    use creso_agents::ProviderId;

    use super::super::{PilotProvider, PilotSettings};

    fn entry(provider: ProviderId, priority: u8) -> PilotProvider {
        PilotProvider {
            priority,
            ..PilotProvider::new(provider)
        }
    }

    fn settings(entries: Vec<PilotProvider>) -> PilotSettings {
        PilotSettings {
            providers: entries,
            ..PilotSettings::default()
        }
    }

    fn order(settings: &PilotSettings) -> Vec<(ProviderId, u8)> {
        settings
            .providers
            .iter()
            .map(|e| (e.provider, e.priority))
            .collect()
    }

    #[test]
    fn arrows_only_move_within_a_priority() {
        let mut s = settings(vec![
            entry(ProviderId::Claude, 0),
            entry(ProviderId::Codex, 0),
            entry(ProviderId::OpenCode, 1),
        ]);
        assert!(!s.can_move_provider(0, true));
        assert!(s.can_move_provider(0, false));
        assert!(!s.can_move_provider(1, false), "group boundary");
        assert!(!s.can_move_provider(2, true), "group boundary");
        assert!(!s.can_move_provider(3, true), "out of range");
        assert!(s.move_provider(1, true));
        assert_eq!(order(&s).first(), Some(&(ProviderId::Codex, 0)));
        assert!(!s.move_provider(1, false));
    }

    #[test]
    fn a_new_priority_moves_the_entry_into_its_group() {
        let mut s = settings(vec![
            entry(ProviderId::Claude, 0),
            entry(ProviderId::Codex, 1),
            entry(ProviderId::OpenCode, 1),
        ]);
        assert_eq!(s.set_provider_priority(0, 1), Some(0));
        assert_eq!(s.set_provider_priority(2, 0), Some(0));
        assert_eq!(
            order(&s),
            [
                (ProviderId::OpenCode, 0),
                (ProviderId::Claude, 1),
                (ProviderId::Codex, 1)
            ]
        );
        assert_eq!(s.set_provider_priority(5, 0), None);
    }

    #[test]
    fn the_first_provider_follows_priority_and_the_override() {
        let mut s = settings(vec![
            entry(ProviderId::Claude, 1),
            entry(ProviderId::Codex, 0),
        ]);
        assert_eq!(
            s.first_provider_for(3).map(|e| e.provider),
            Some(ProviderId::Codex)
        );
        s.issue_overrides.insert(3, entry(ProviderId::Claude, 5));
        assert_eq!(
            s.first_provider_for(3).map(|e| e.provider),
            Some(ProviderId::Claude)
        );
        assert_eq!(settings(Vec::new()).first_provider_for(3), None);
    }

    #[test]
    fn sorting_keeps_list_order_within_a_priority() {
        let mut s = settings(vec![
            entry(ProviderId::Codex, 2),
            entry(ProviderId::Claude, 0),
            entry(ProviderId::OpenCode, 2),
        ]);
        s.sort_providers();
        assert_eq!(
            order(&s),
            [
                (ProviderId::Claude, 0),
                (ProviderId::Codex, 2),
                (ProviderId::OpenCode, 2)
            ]
        );
    }
}
