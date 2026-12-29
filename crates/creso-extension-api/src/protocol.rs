//! Version 1 protocol. Each process receives one request and writes one response.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Version required in an extension manifest.
pub const VERSION: u32 = 1;

/// Request from CresoEdit to the extension.
#[derive(Deserialize, Serialize)]
#[non_exhaustive]
pub struct Request {
    /// Operation to perform.
    pub action: Action,
    /// Optional credential for providers that need sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
}

impl Request {
    /// A request for `action` without a credential.
    pub const fn new(action: Action) -> Self {
        Self {
            action,
            secret: None,
        }
    }
}

with!(Request {
    with_secret(secret: some String),
});

impl fmt::Debug for Request {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Request").finish_non_exhaustive()
    }
}

/// Operations supported by a sidebar extension.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Action {
    /// List children of `parent` (or roots when `parent` is `None`), optionally filtered.
    #[non_exhaustive]
    List {
        /// Parent entry id, or `None` for the top level.
        parent: Option<String>,
        /// Free-text filter supplied by the host UI.
        query: String,
        /// One-based page number for paginated listings (the first page is 1).
        page: u32,
    },
    /// Open a document by provider-specific id.
    #[non_exhaustive]
    Open {
        /// Entry id from a previous [`Action::List`] response.
        id: String,
    },
    /// Persist edited document text.
    #[non_exhaustive]
    Save {
        /// Entry id being saved.
        id: String,
        /// Revision the host last received (optimistic concurrency).
        revision: String,
        /// Full document text.
        text: String,
    },
    /// Create a folder or an empty document. Requires `document_management`.
    #[non_exhaustive]
    Create {
        /// Destination folder. Only folders can be created at the root.
        parent: Option<String>,
        /// Kind of entry to create.
        kind: ItemKind,
        /// Name entered by the user.
        title: String,
    },
    /// Change the name only. Requires `document_management`.
    #[non_exhaustive]
    Rename {
        /// Entry as last listed.
        item: Item,
        /// New name.
        title: String,
    },
    /// Move a document into a folder. Requires `document_management`.
    #[non_exhaustive]
    Move {
        /// Document as last listed.
        item: Item,
        /// Destination folder id.
        parent: String,
    },
    /// Move a document or empty folder to the trash. Requires `document_management`.
    #[non_exhaustive]
    Trash {
        /// Entry confirmed by the user.
        item: Item,
    },
}

/// Response to a single request.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Response {
    /// Acknowledgement of [`Action::Create`].
    Created {
        /// The new entry, including its assigned id.
        item: Item,
    },
    /// Acknowledgement of a rename, move or trash request.
    Changed,
    /// Listing page.
    List {
        /// Entries for this page.
        items: Vec<Item>,
        /// Whether another page may exist.
        #[serde(default)]
        has_more: bool,
    },
    /// Full document payload for the editor.
    Document {
        /// Display title.
        title: String,
        /// Language id for syntax highlighting (e.g. `markdown`).
        language: String,
        /// Full document text.
        text: String,
        /// Opaque revision token for later [`Action::Save`] calls.
        revision: String,
    },
    /// Successful save acknowledgement.
    Saved {
        /// Updated revision after the write.
        revision: String,
    },
    /// Provider-reported failure.
    Error {
        /// Human-readable message for the host toast/status.
        message: String,
        /// When `true`, the host should prompt for credentials.
        #[serde(default)]
        needs_credentials: bool,
    },
}

/// An entry in the sidebar, addressed by a provider-specific ID.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Item {
    /// Stable provider-specific identifier.
    pub id: String,
    /// User-visible label.
    pub label: String,
    /// How the host should open this entry.
    pub kind: ItemKind,
}

impl Action {
    /// [`Action::Create`] in a folder, or a root folder.
    pub fn create(parent: Option<String>, kind: ItemKind, title: impl Into<String>) -> Self {
        Self::Create {
            parent,
            kind,
            title: title.into(),
        }
    }

    /// [`Action::Rename`] an existing entry.
    pub fn rename(item: Item, title: impl Into<String>) -> Self {
        Self::Rename {
            item,
            title: title.into(),
        }
    }

    /// [`Action::Move`] a document into a folder.
    pub fn move_document(item: Item, parent: impl Into<String>) -> Self {
        Self::Move {
            item,
            parent: parent.into(),
        }
    }

    /// [`Action::Trash`] an existing entry.
    pub const fn trash(item: Item) -> Self {
        Self::Trash { item }
    }

    /// [`Action::List`]: page `page` of the children of `parent` matching `query`.
    pub fn list(parent: Option<String>, query: impl Into<String>, page: u32) -> Self {
        Self::List {
            parent,
            query: query.into(),
            page,
        }
    }

    /// [`Action::Open`]: open the document `id`.
    pub fn open(id: impl Into<String>) -> Self {
        Self::Open { id: id.into() }
    }

    /// [`Action::Save`]: save `text` as the document `id`, based on `revision`.
    pub fn save(
        id: impl Into<String>,
        revision: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        Self::Save {
            id: id.into(),
            revision: revision.into(),
            text: text.into(),
        }
    }
}

impl Item {
    /// A list entry.
    pub fn new(id: impl Into<String>, label: impl Into<String>, kind: ItemKind) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind,
        }
    }
}

/// How CresoEdit opens a sidebar entry.
///
/// Since API 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ItemKind {
    /// Expandable container; list its children.
    Folder,
    /// Openable document.
    Document,
}
