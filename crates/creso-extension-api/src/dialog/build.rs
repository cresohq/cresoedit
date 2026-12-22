//! Constructors and `with_…` methods of the dialog types.

use serde_json::Value;

use super::{
    Answer, Button, Field, FieldKind, Input, Level, Notification, Pick, PickItem, Response,
};

impl Pick {
    /// A list of `items` to pick one from, without a placeholder.
    pub fn new(token: impl Into<String>, title: impl Into<String>, items: Vec<PickItem>) -> Self {
        Self {
            token: token.into(),
            title: title.into(),
            placeholder: None,
            items,
            multiple: false,
        }
    }
}

with!(Pick {
    with_placeholder(placeholder: some String),
    with_multiple(multiple: copy bool),
});

impl PickItem {
    /// An item without detail text.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            detail: None,
        }
    }
}

with!(PickItem {
    with_detail(detail: some String),
});

impl Input {
    /// A form with `fields`.
    pub fn new(token: impl Into<String>, title: impl Into<String>, fields: Vec<Field>) -> Self {
        Self {
            token: token.into(),
            title: title.into(),
            fields,
        }
    }
}

impl Field {
    /// A field without default value or error.
    pub fn new(id: impl Into<String>, label: impl Into<String>, kind: FieldKind) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind,
            default: None,
            error: None,
        }
    }
}

with!(Field {
    with_default(default: some Value),
    with_error(error: some String),
});

impl Notification {
    /// An information without buttons, which needs no answer.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            token: None,
            level: Level::Info,
            text: text.into(),
            buttons: Vec::new(),
        }
    }
}

with!(Notification {
    with_token(token: some String),
    with_level(level: copy Level),
    with_buttons(buttons: into Vec<Button>),
});

impl Button {
    /// A button.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
        }
    }
}

impl Answer {
    /// The answer `response` to the dialog with `token`.
    pub fn new(token: impl Into<String>, response: Response) -> Self {
        Self {
            token: token.into(),
            response,
        }
    }
}

impl Response {
    /// [`Response::Picked`]: the items `ids` were picked.
    pub const fn picked(ids: Vec<String>) -> Self {
        Self::Picked { ids }
    }

    /// [`Response::Submitted`]: the form was submitted with `values` by field id.
    pub const fn submitted(values: std::collections::BTreeMap<String, Value>) -> Self {
        Self::Submitted { values }
    }

    /// [`Response::Button`]: the button `id` was pressed.
    pub fn button(id: impl Into<String>) -> Self {
        Self::Button { id: id.into() }
    }
}
