//! Interactive list picker popup for `/provider`, `/profile`, `/model`, `/mode`, `/effort`,
//! `/chats`, and `/archived`.

use crate::commands::ValueKind;
use crate::switching::PickerOption;

/// Which session setting the open picker edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PickerKind {
    /// Switch the agent of the chat.
    Provider,
    /// Switch the account of the chat.
    Profile,
    /// Switch the model.
    Model,
    /// Switch how much the agent may do without asking.
    Mode,
    /// Switch how much the model thinks.
    Effort,
    /// Open another chat. Typing searches the titles.
    Chats,
    /// Open a chat of the archive. Typing searches the titles.
    Archived,
}

impl PickerKind {
    /// Title shown on the picker border.
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Provider => " Switch Provider (↑/↓ Enter · Esc close) ",
            Self::Profile => " Switch Profile (↑/↓ Enter · Esc close) ",
            Self::Model => " Switch Model (↑/↓ Enter · Esc close) ",
            Self::Mode => " Switch Mode (↑/↓ Enter · Esc close) ",
            Self::Effort => " Switch Effort (↑/↓ Enter · Esc close) ",
            Self::Chats => " Open Chat (type to search · ↑/↓ Enter · Esc close) ",
            Self::Archived => " Open Archived Chat (type to search · ↑/↓ Enter · Esc close) ",
        }
    }

    /// What the list contains.
    pub(crate) const fn values(self) -> ValueKind {
        match self {
            Self::Provider => ValueKind::Provider,
            Self::Profile => ValueKind::Profile,
            Self::Model => ValueKind::Model,
            Self::Mode => ValueKind::Mode,
            Self::Effort => ValueKind::Effort,
            Self::Chats | Self::Archived => ValueKind::None,
        }
    }
}

/// Active picker state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PickerState {
    pub(crate) kind: PickerKind,
    /// The entries that match what was typed.
    pub(crate) items: Vec<PickerOption>,
    pub(crate) selected: usize,
    all: Vec<PickerOption>,
    /// What was typed to search the entries.
    pub(crate) search: String,
}

impl PickerState {
    /// Opens a picker with `items`, selecting the entry marked `current` (or index 0).
    pub(crate) fn new(kind: PickerKind, items: Vec<PickerOption>) -> Self {
        let selected = items
            .iter()
            .position(|item| item.detail.split(" · ").any(|tag| tag == "current"))
            .unwrap_or(0);
        Self {
            kind,
            all: items.clone(),
            items,
            selected,
            search: String::new(),
        }
    }

    /// Changes what is searched, in a list that can be.
    pub(crate) fn edit_search(&mut self, edit: impl FnOnce(&mut String)) {
        if !matches!(self.kind, PickerKind::Chats | PickerKind::Archived) {
            return;
        }
        edit(&mut self.search);
        let search = self.search.to_lowercase();
        let finds = |item: &&PickerOption| {
            let text = format!("{} {}", item.label, item.detail).to_lowercase();
            search.split_whitespace().all(|word| text.contains(word))
        };
        self.items = self.all.iter().filter(finds).cloned().collect();
        self.selected = 0;
    }

    /// Moves selection up one item.
    pub(crate) const fn move_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    /// Moves selection down one item.
    pub(crate) const fn move_down(&mut self) {
        if self.selected + 1 < self.items.len() {
            self.selected += 1;
        }
    }

    /// Returns the currently highlighted option.
    pub(crate) fn current(&self) -> Option<&PickerOption> {
        self.items.get(self.selected)
    }
}
