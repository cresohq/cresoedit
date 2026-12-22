//! What a command may read and change in the focused document.

use serde::Deserialize;

/// Access granted when the user invokes a contributed command.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum EditorAccess {
    /// The plugin receives the command ID only.
    #[default]
    None,
    /// The plugin receives the active selection and language.
    ReadSelection,
    /// The plugin can also propose replacing that selection.
    EditSelection,
    /// The command receives the whole focused document with its selection
    /// (`kind = "extension"`).
    ReadDocument,
    /// The command can also propose edits to that document (`kind = "extension"`).
    EditDocument,
}

impl EditorAccess {
    /// Whether the command receives only the selected text.
    pub const fn reads_selection(self) -> bool {
        matches!(self, Self::ReadSelection | Self::EditSelection)
    }

    /// Whether the command receives the whole document.
    pub const fn reads_document(self) -> bool {
        matches!(self, Self::ReadDocument | Self::EditDocument)
    }

    /// Whether the command may replace the selection.
    pub const fn edits_selection(self) -> bool {
        matches!(self, Self::EditSelection | Self::EditDocument)
    }

    /// What it allows, for the trust dialog. `None` without access.
    pub(crate) const fn describe(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::ReadSelection => Some("reads the selection"),
            Self::EditSelection => Some("reads and edits the selection"),
            Self::ReadDocument => Some("reads the open file"),
            Self::EditDocument => Some("reads and edits the open file"),
        }
    }

    /// The access that covers both.
    pub(crate) const fn union(self, other: Self) -> Self {
        let edits = self.edits_selection() || other.edits_selection();
        if self.reads_document() || other.reads_document() {
            if edits {
                Self::EditDocument
            } else {
                Self::ReadDocument
            }
        } else if edits {
            Self::EditSelection
        } else if self.reads_selection() || other.reads_selection() {
            Self::ReadSelection
        } else {
            Self::None
        }
    }
}
