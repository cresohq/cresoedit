//! One-shot turn watchers keyed by project and chat.
//!
//! Chat ids are only unique inside one project (`<provider>-<time>-<seq>`), so two projects can
//! hand out the same id. Every lookup goes through the canonical project path as well, so a turn
//! ending in one project never consumes or fires another project's callback.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Watchers of type `W`, keyed by canonical project path and chat id.
pub(super) struct WatcherMap<W> {
    by_chat: HashMap<PathBuf, HashMap<String, W>>,
}

impl<W> Default for WatcherMap<W> {
    fn default() -> Self {
        Self {
            by_chat: HashMap::new(),
        }
    }
}

impl<W> WatcherMap<W> {
    /// `true` when no chat in any project is watched.
    pub(super) fn is_empty(&self) -> bool {
        self.by_chat.is_empty()
    }

    /// Registers `watcher` for `chat_id` of `project`, replacing an earlier one of the same chat.
    pub(super) fn insert(&mut self, project: PathBuf, chat_id: String, watcher: W) {
        self.by_chat
            .entry(project)
            .or_default()
            .insert(chat_id, watcher);
    }

    /// The watcher of `chat_id` in `project`.
    pub(super) fn get(&self, project: &Path, chat_id: &str) -> Option<&W> {
        self.by_chat.get(project)?.get(chat_id)
    }

    /// `true` when `chat_id` of `project` is watched.
    pub(super) fn contains(&self, project: &Path, chat_id: &str) -> bool {
        self.get(project, chat_id).is_some()
    }

    /// Removes and returns the watcher of `chat_id` in `project`.
    pub(super) fn remove(&mut self, project: &Path, chat_id: &str) -> Option<W> {
        let chats = self.by_chat.get_mut(project)?;
        let watcher = chats.remove(chat_id);
        if chats.is_empty() {
            self.by_chat.remove(project);
        }
        watcher
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::WatcherMap;

    /// Stand-in for a PR review sink: records which PR each delivered reply went to.
    type ReviewSink = Box<dyn FnOnce(&str, &mut Vec<(u64, String)>)>;

    fn review_sink(pr: u64) -> ReviewSink {
        Box::new(move |text, posted| posted.push((pr, text.to_owned())))
    }

    /// What `fire_turn_watcher` does when a chat's turn ends.
    fn complete(
        watchers: &mut WatcherMap<ReviewSink>,
        project: &Path,
        chat_id: &str,
        text: &str,
        posted: &mut Vec<(u64, String)>,
    ) {
        if let Some(sink) = watchers.remove(project, chat_id) {
            sink(text, posted);
        }
    }

    #[test]
    fn equal_chat_ids_in_two_projects_never_share_callbacks() {
        let a = PathBuf::from("/projects/a");
        let b = PathBuf::from("/projects/b");
        let chat = "claude-1765000000-1";
        for a_first in [true, false] {
            let mut watchers = WatcherMap::default();
            watchers.insert(a.clone(), chat.to_owned(), review_sink(1));
            watchers.insert(b.clone(), chat.to_owned(), review_sink(2));
            let mut posted = Vec::new();
            let order = if a_first { [&a, &b] } else { [&b, &a] };
            for project in order {
                let text = format!("reply of {}", project.display());
                complete(&mut watchers, project, chat, &text, &mut posted);
            }
            posted.sort();
            assert_eq!(
                posted,
                vec![
                    (1, String::from("reply of /projects/a")),
                    (2, String::from("reply of /projects/b")),
                ]
            );
            assert!(watchers.is_empty());
        }
    }

    #[test]
    fn a_project_without_a_watcher_does_not_consume_another_projects_watcher() {
        let a = PathBuf::from("/projects/a");
        let b = PathBuf::from("/projects/b");
        let mut watchers = WatcherMap::default();
        watchers.insert(b.clone(), String::from("chat-1"), review_sink(2));
        let mut posted = Vec::new();
        complete(&mut watchers, &a, "chat-1", "reply of a", &mut posted);
        assert_eq!(posted, Vec::<(u64, String)>::new());
        assert!(!watchers.contains(&a, "chat-1"));
        assert!(watchers.contains(&b, "chat-1"));
        assert!(watchers.remove(&a, "chat-1").is_none());
        complete(&mut watchers, &b, "chat-1", "reply of b", &mut posted);
        assert_eq!(posted, vec![(2, String::from("reply of b"))]);
    }
}
