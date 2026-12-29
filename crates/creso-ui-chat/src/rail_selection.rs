//! Multi-selection of chats in the fullscreen rail's `ACTIVE` list.
//!
//! Shift-click selects a range from the anchor, Cmd-click (Ctrl on Linux) toggles one chat, and
//! the archive button of a selected row archives every selected chat, like the Git Changes list.
//! [`RailSelection`] is GPUI-free; the click and archive handlers in `sessions.rs` wire it up.

use std::collections::HashSet;

/// Selected chats (by `chat_id`) and the anchor of the next Shift-click range.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct RailSelection {
    selected: HashSet<String>,
    anchor: Option<String>,
}

impl RailSelection {
    /// Plain click: the clicked chat alone is selected and becomes the anchor.
    pub(crate) fn select_only(&mut self, chat_id: &str) {
        self.selected.clear();
        self.selected.insert(chat_id.to_owned());
        self.anchor = Some(chat_id.to_owned());
    }

    /// Cmd/Ctrl-click: adds or removes one chat; it becomes the anchor either way.
    pub(crate) fn toggle(&mut self, chat_id: &str) {
        if !self.selected.remove(chat_id) {
            self.selected.insert(chat_id.to_owned());
        }
        self.anchor = Some(chat_id.to_owned());
    }

    /// Shift-click: selects every chat between the anchor and `target` in the rail's `order`.
    /// Without an anchor in the list, only `target` is selected and becomes the anchor.
    pub(crate) fn select_range(&mut self, order: &[&str], target: &str) {
        let anchor_index = self
            .anchor
            .as_deref()
            .and_then(|anchor| order.iter().position(|id| *id == anchor));
        let target_index = order.iter().position(|id| *id == target);
        let (Some(start), Some(end)) = (anchor_index, target_index) else {
            self.select_only(target);
            return;
        };
        let (lo, hi) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        self.selected = order
            .iter()
            .skip(lo)
            .take(hi - lo + 1)
            .map(|id| (*id).to_owned())
            .collect();
    }

    pub(crate) fn contains(&self, chat_id: &str) -> bool {
        self.selected.contains(chat_id)
    }

    /// Selected rows are only drawn as such once two or more listed chats are selected: a single
    /// selected chat is just the one a plain click opened, which the active highlight shows.
    pub(crate) fn shows_marks<'a>(&self, listed: impl IntoIterator<Item = &'a str>) -> bool {
        listed
            .into_iter()
            .filter(|id| self.selected.contains(*id))
            .nth(1)
            .is_some()
    }

    /// Chats a row action on `clicked` applies to, in the rail's `order`: every listed selected
    /// chat when `clicked` is selected, otherwise just `clicked`.
    pub(crate) fn action_targets<'a>(&self, order: &[&'a str], clicked: &'a str) -> Vec<&'a str> {
        if !self.selected.contains(clicked) {
            return vec![clicked];
        }
        let targets: Vec<&str> = order
            .iter()
            .copied()
            .filter(|id| self.selected.contains(*id))
            .collect();
        if targets.is_empty() {
            vec![clicked]
        } else {
            targets
        }
    }

    /// Drops chats that left the list (archived, closed, moved).
    pub(crate) fn retain_listed(&mut self, listed: &[&str]) {
        self.selected.retain(|id| listed.contains(&id.as_str()));
        if self
            .anchor
            .as_deref()
            .is_some_and(|anchor| !listed.contains(&anchor))
        {
            self.anchor = None;
        }
    }

    pub(crate) fn clear(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }
}

#[cfg(test)]
mod tests;
