//! Pure rules behind extension dialogs: which dialog wins the window, filtering pick lists,
//! checking form values, and the progress items of the status bar.

use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

use creso_extension_api::dialog::{Field, FieldKind, PickItem, number_fits};
use creso_extensions::session::{Progress, SessionKey, SessionRegistry};
use serde_json::Value;

/// Who showed a dialog and where its answer goes.
#[derive(Debug, Clone)]
pub(crate) enum Origin {
    /// A declared command of a per-action extension; the answer starts the process again.
    Command { addon: String, command: String },
    /// A running session; the answer is a message to it, or editor input on `handle` when the
    /// dialog belongs to an open custom editor document.
    Session {
        registry: Weak<SessionRegistry>,
        key: SessionKey,
        handle: Option<creso_extension_api::session::Handle>,
    },
}

impl Origin {
    /// Package id of the extension.
    pub(crate) fn extension(&self) -> &str {
        match self {
            Self::Command { addon, .. } => addon,
            Self::Session { key, .. } => &key.extension_id,
        }
    }

    /// Whether the dialog came from the session `key`.
    pub(crate) fn is_session(&self, key: &SessionKey) -> bool {
        matches!(self, Self::Session { key: own, .. } if own == key)
    }
}

/// What happens to a dialog that arrives while the window may already show one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arrival {
    /// Nothing is open: show it.
    Show,
    /// The same extension showed the open dialog: the new one replaces it and the old one is
    /// answered as cancelled.
    Replace,
    /// Another extension or another window dialog is open: the new one is answered as cancelled.
    Busy,
}

/// What the window shows as its modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpenModal<'a> {
    Nothing,
    /// A modal of the editor itself, such as Settings.
    Editor,
    /// A dialog of the extension with this id.
    Extension(&'a str),
}

pub(crate) fn arrival(open: OpenModal<'_>, incoming: &str) -> Arrival {
    match open {
        OpenModal::Nothing => Arrival::Show,
        OpenModal::Extension(extension) if extension == incoming => Arrival::Replace,
        OpenModal::Extension(_) | OpenModal::Editor => Arrival::Busy,
    }
}

/// Indices of the items whose label or detail contains every word of `query`, ignoring case,
/// in the extension's order.
pub(crate) fn matching_items(items: &[PickItem], query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            if words.is_empty() {
                return true;
            }
            let label = item.label.to_lowercase();
            let detail = item.detail.as_deref().unwrap_or_default().to_lowercase();
            words
                .iter()
                .all(|word| label.contains(word) || detail.contains(word))
        })
        .map(|(index, _)| index)
        .collect()
}

/// What the user entered in one field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Entry {
    Text(String),
    Checked(bool),
    Choice(Option<usize>),
}

/// The field's starting entry from its default.
pub(crate) fn initial_entry(field: &Field) -> Entry {
    match (&field.kind, &field.default) {
        (FieldKind::Checkbox, default) => {
            Entry::Checked(default.as_ref().and_then(Value::as_bool).unwrap_or(false))
        }
        (FieldKind::Choice { options }, default) => Entry::Choice(
            default
                .as_ref()
                .and_then(Value::as_str)
                .and_then(|choice| options.iter().position(|option| option == choice)),
        ),
        (_, Some(Value::String(text))) => Entry::Text(text.clone()),
        (_, Some(Value::Number(number))) => Entry::Text(number.to_string()),
        _ => Entry::Text(String::new()),
    }
}

/// The values to send, or one error message per field (`None` where the field is fine).
pub(crate) fn submit(
    fields: &[Field],
    entries: &[Entry],
) -> Result<BTreeMap<String, Value>, Vec<Option<String>>> {
    let mut values = BTreeMap::new();
    let mut errors = Vec::with_capacity(fields.len());
    for (index, field) in fields.iter().enumerate() {
        match value(field, entries.get(index)) {
            Ok(value) => {
                values.insert(field.id.clone(), value);
                errors.push(None);
            }
            Err(error) => errors.push(Some(error)),
        }
    }
    if errors.iter().any(Option::is_some) {
        Err(errors)
    } else {
        Ok(values)
    }
}

fn value(field: &Field, entry: Option<&Entry>) -> Result<Value, String> {
    match (&field.kind, entry) {
        (FieldKind::Text { .. } | FieldKind::Multiline, Some(Entry::Text(text))) => {
            Ok(Value::String(text.clone()))
        }
        (FieldKind::Number { min, max }, Some(Entry::Text(text))) => {
            let number = text.trim().parse::<f64>().ok().filter(|n| n.is_finite());
            match number {
                Some(number) if number_fits(number, *min, *max) => Ok(number_value(number)),
                _ => Err(number_hint(*min, *max)),
            }
        }
        (FieldKind::Checkbox, Some(Entry::Checked(checked))) => Ok(Value::Bool(*checked)),
        (FieldKind::Choice { options }, Some(Entry::Choice(choice))) => choice
            .and_then(|index| options.get(index))
            .map(|option| Value::String(option.clone()))
            .ok_or_else(|| "Choose one".to_owned()),
        _ => Err("Missing value".to_owned()),
    }
}

/// Whole numbers stay integers on the wire.
fn number_value(number: f64) -> Value {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "only whole numbers well inside the i64 range are converted"
    )]
    let whole = number as i64;
    if number.fract() == 0.0 && number.abs() < 9.0e15 {
        Value::from(whole)
    } else {
        serde_json::Number::from_f64(number).map_or(Value::Null, Value::Number)
    }
}

fn number_hint(min: Option<f64>, max: Option<f64>) -> String {
    match (min, max) {
        (Some(min), Some(max)) => format!("Enter a number from {min} to {max}"),
        (Some(min), None) => format!("Enter a number of at least {min}"),
        (None, Some(max)) => format!("Enter a number of at most {max}"),
        (None, None) => "Enter a number".to_owned(),
    }
}

/// One running request that reports progress.
#[derive(Debug)]
pub(crate) struct ProgressItem {
    pub(crate) key: SessionKey,
    pub(crate) registry: Weak<SessionRegistry>,
    pub(crate) progress: Progress,
}

/// Progress of every session in the window, oldest first.
#[derive(Debug, Default)]
pub(crate) struct ProgressList {
    items: Vec<ProgressItem>,
}

impl ProgressList {
    /// Adds or updates the item of `progress.request`. Returns whether anything changed.
    pub(crate) fn update(
        &mut self,
        key: SessionKey,
        registry: Weak<SessionRegistry>,
        progress: Progress,
    ) -> bool {
        let existing = self
            .items
            .iter_mut()
            .find(|item| item.key == key && item.progress.request == progress.request);
        match existing {
            Some(item) if item.progress == progress => false,
            Some(item) => {
                item.progress = progress;
                true
            }
            None => {
                self.items.push(ProgressItem {
                    key,
                    registry,
                    progress,
                });
                true
            }
        }
    }

    /// Removes the item of `request`. Returns whether it existed.
    pub(crate) fn done(&mut self, key: &SessionKey, request: u64) -> bool {
        let before = self.items.len();
        self.items
            .retain(|item| !(item.key == *key && item.progress.request == request));
        self.items.len() != before
    }

    /// Removes every item of the session `key`. Returns whether any existed.
    pub(crate) fn ended(&mut self, key: &SessionKey) -> bool {
        let before = self.items.len();
        self.items.retain(|item| item.key != *key);
        self.items.len() != before
    }

    pub(crate) fn items(&self) -> &[ProgressItem] {
        &self.items
    }

    /// The registry to cancel `request` of session `key` with, while it still shows.
    pub(crate) fn cancel_target(
        &self,
        key: &SessionKey,
        request: u64,
    ) -> Option<Arc<SessionRegistry>> {
        self.items
            .iter()
            .find(|item| item.key == *key && item.progress.request == request)?
            .registry
            .upgrade()
    }
}

#[cfg(test)]
mod tests;
