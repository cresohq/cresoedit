//! Constructors and `with_…` methods of the view and panel types.

use std::collections::BTreeMap;

use serde_json::Value;

use super::panel::{
    Action, Detail, EventParams, Form, Icon, KeyValue, PanelEvent, PanelModel, Row, Rows,
    RowsParams, Table, Tone,
};
use super::{ActivateParams, Activation, Event, EventBatch, HostAction, RenderParams, TreeItem};
use crate::dialog::Field;

impl EventBatch {
    /// `events` in the order they happened, none dropped.
    pub const fn new(events: Vec<Event>) -> Self {
        Self {
            events,
            dropped: false,
        }
    }
}

with!(EventBatch {
    with_dropped(dropped: copy bool),
});

impl RenderParams {
    /// Render the view `view`.
    pub fn new(view: impl Into<String>) -> Self {
        Self { view: view.into() }
    }
}

impl ActivateParams {
    /// A click on the view `view` itself (a status item).
    pub fn new(view: impl Into<String>) -> Self {
        Self {
            view: view.into(),
            item: None,
        }
    }
}

with!(ActivateParams {
    with_item(item: some String),
});

impl TreeItem {
    /// A collapsed row without description or children.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            description: None,
            children: Vec::new(),
            expanded: false,
        }
    }
}

with!(TreeItem {
    with_description(description: some String),
    with_children(children: into Vec<TreeItem>),
    with_expanded(expanded: copy bool),
});

impl Activation {
    /// An answer that does nothing, the same as `Activation::default()`.
    pub const fn new() -> Self {
        Self {
            message: None,
            refresh: false,
            action: None,
        }
    }
}

with!(Activation {
    with_message(message: some String),
    with_refresh(refresh: copy bool),
    with_action(action: some HostAction),
});

impl Action {
    /// A header button without an icon.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
        }
    }
}

with!(Action {
    with_icon(icon: opt Icon),
});

impl KeyValue {
    /// A detail row in the default tone.
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
            tone: Tone::Default,
        }
    }
}

with!(KeyValue {
    with_tone(tone: copy Tone),
});

impl Detail {
    /// An empty detail section, the same as `Detail::default()`.
    pub fn new() -> Self {
        Self::default()
    }
}

with!(Detail {
    with_title(title: some String),
    with_text(text: some String),
    with_mono(mono: copy bool),
    with_rows(rows: into Vec<KeyValue>),
    with_table(table: some Table),
});

impl Table {
    /// A table with the headers `columns` and no rows.
    pub const fn new(columns: Vec<String>) -> Self {
        Self {
            columns,
            rows: Vec::new(),
        }
    }
}

with!(Table {
    with_rows(rows: into Vec<Vec<String>>),
});

impl Form {
    /// A form with `fields` and the button text `submit`, without a title.
    pub fn new(submit: impl Into<String>, fields: Vec<Field>) -> Self {
        Self {
            title: None,
            submit: submit.into(),
            fields,
        }
    }
}

with!(Form {
    with_title(title: some String),
});

impl PanelModel {
    /// An empty panel, the same as `PanelModel::default()`.
    pub fn new() -> Self {
        Self::default()
    }
}

with!(PanelModel {
    with_actions(actions: into Vec<Action>),
    with_search(search: some String),
    with_total(total: copy usize),
    with_empty(empty: some String),
    with_selected(selected: some String),
    with_detail(detail: some Detail),
    with_form(form: some Form),
});

impl Row {
    /// A row in the default tone, without subtitle or icon.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            icon: None,
            tone: Tone::Default,
        }
    }
}

with!(Row {
    with_subtitle(subtitle: some String),
    with_icon(icon: opt Icon),
    with_tone(tone: copy Tone),
});

impl RowsParams {
    /// `limit` rows of the view `view` from `offset`, without a search query.
    pub fn new(view: impl Into<String>, offset: usize, limit: usize) -> Self {
        Self {
            view: view.into(),
            offset,
            limit,
            query: String::new(),
        }
    }
}

with!(RowsParams {
    with_query(query: into String),
});

impl Rows {
    /// A page of `rows` out of `total`.
    pub const fn new(rows: Vec<Row>, total: usize) -> Self {
        Self { rows, total }
    }
}

impl EventParams {
    /// `event` in the panel `view`.
    pub fn new(view: impl Into<String>, event: PanelEvent) -> Self {
        Self {
            view: view.into(),
            event,
        }
    }
}

impl Event {
    /// [`Event::Visibility`]: the view `view` was shown or hidden.
    pub fn visibility(view: impl Into<String>, visible: bool) -> Self {
        Self::Visibility {
            view: view.into(),
            visible,
        }
    }

    /// [`Event::Project`]: the project changed to `root`.
    pub const fn project(root: Option<String>, remote: bool) -> Self {
        Self::Project { root, remote }
    }

    /// [`Event::ActiveFile`]: the focused file changed.
    pub const fn active_file(path: Option<String>, language: Option<String>) -> Self {
        Self::ActiveFile { path, language }
    }

    /// [`Event::Saved`]: the file `path` was saved.
    pub fn saved(path: impl Into<String>) -> Self {
        Self::Saved { path: path.into() }
    }
}

impl PanelEvent {
    /// [`PanelEvent::Select`]: the row `row` was selected.
    pub fn select(row: impl Into<String>) -> Self {
        Self::Select { row: row.into() }
    }

    /// [`PanelEvent::Action`]: the header action `action` was used.
    pub fn action(action: impl Into<String>) -> Self {
        Self::Action {
            action: action.into(),
        }
    }

    /// [`PanelEvent::Submit`]: the form was submitted with `values` by field id.
    pub const fn submit(values: BTreeMap<String, Value>) -> Self {
        Self::Submit { values }
    }
}
