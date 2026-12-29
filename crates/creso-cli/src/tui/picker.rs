//! Interactive list picker popup for `/provider`, `/profile`, `/model`, `/mode`, and `/effort`.

use crate::commands::ValueKind;
use crate::switching::PickerOption;

/// Which session setting the open picker edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PickerKind {
    /// Switch active provider (`AgentHub` restart + history handoff).
    Provider,
    /// Switch active account profile (restart + account handoff).
    Profile,
    /// Switch model live via `set_config_option`.
    Model,
    /// Switch how much the agent may do without asking.
    Mode,
    /// Switch how much the model thinks.
    Effort,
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
        }
    }
}

/// Active picker state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PickerState {
    pub(crate) kind: PickerKind,
    pub(crate) items: Vec<PickerOption>,
    pub(crate) selected: usize,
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
            items,
            selected,
        }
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
