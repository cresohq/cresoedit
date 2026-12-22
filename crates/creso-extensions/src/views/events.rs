//! Events waiting for the next batch, combined so that only current information is sent.

use creso_extension_api::ui::{Event, EventBatch, MAX_EVENTS};

/// Pending events for one extension. Newer project, active-file and visibility events replace
/// older ones; saving a file again moves it to the end.
#[derive(Debug, Default)]
pub(super) struct EventQueue {
    events: Vec<Event>,
    dropped: bool,
}

impl EventQueue {
    pub(super) fn push(&mut self, event: Event) {
        self.events.retain(|queued| !replaces(&event, queued));
        self.events.push(event);
        while self.events.len() > MAX_EVENTS {
            // Drop the oldest save first; the others carry current state.
            let index = self
                .events
                .iter()
                .position(|queued| matches!(queued, Event::Saved { .. }))
                .unwrap_or(0);
            self.events.remove(index);
            self.dropped = true;
        }
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub(super) fn clear(&mut self) {
        self.events.clear();
        self.dropped = false;
    }

    pub(super) fn take(&mut self) -> EventBatch {
        EventBatch::new(std::mem::take(&mut self.events))
            .with_dropped(std::mem::take(&mut self.dropped))
    }
}

fn replaces(new: &Event, old: &Event) -> bool {
    match (new, old) {
        (Event::Project { .. }, Event::Project { .. })
        | (Event::ActiveFile { .. }, Event::ActiveFile { .. }) => true,
        (Event::Visibility { view: a, .. }, Event::Visibility { view: b, .. })
        | (Event::Saved { path: a, .. }, Event::Saved { path: b, .. }) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(path: &str) -> Event {
        Event::saved(path)
    }

    #[test]
    fn newer_state_replaces_older_and_saves_are_deduplicated() {
        let mut queue = EventQueue::default();
        queue.push(Event::project(Some("/a".into()), false));
        queue.push(saved("/a/x"));
        queue.push(saved("/a/y"));
        queue.push(saved("/a/x"));
        queue.push(Event::project(None, false));
        queue.push(Event::visibility("files", true));
        queue.push(Event::visibility("files", false));
        let batch = queue.take();
        assert_eq!(
            batch.events,
            vec![
                saved("/a/y"),
                saved("/a/x"),
                Event::project(None, false),
                Event::visibility("files", false),
            ]
        );
        assert!(!batch.dropped && queue.is_empty());
    }

    #[test]
    fn overflow_drops_the_oldest_saves_first() {
        let mut queue = EventQueue::default();
        queue.push(Event::active_file(None, None));
        for index in 0..=MAX_EVENTS {
            queue.push(saved(&index.to_string()));
        }
        let batch = queue.take();
        assert!(batch.dropped);
        assert_eq!(batch.events.len(), MAX_EVENTS);
        assert!(matches!(
            batch.events.first(),
            Some(Event::ActiveFile { .. })
        ));
        assert_eq!(batch.events.get(1), Some(&saved("2")));
    }
}
