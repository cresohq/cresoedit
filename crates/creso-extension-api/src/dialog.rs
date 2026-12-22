//! Native dialogs an extension asks CresoEdit to show: a searchable pick list, a small input form
//! or a notification with buttons. CresoEdit draws them; the extension only sends data.
//!
//! Every dialog carries an opaque `token`. The user's answer comes back as an [`Answer`] with the
//! same token: as [`crate::extension::Event::Answer`] for per-action extensions, or as
//! [`crate::session::HostMessage::Answer`] in a session. Put whatever the extension needs to
//! continue into the token, so it does not have to remember anything between invocations.
//!
//! Each window shows one dialog at a time. A newer dialog from the same extension replaces an
//! unanswered older one, which is answered [`Response::Cancelled`]. A dialog that arrives while
//! another extension's dialog is open is answered [`Response::Cancelled`] right away.

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

mod build;

/// Most items of a pick list.
pub const MAX_ITEMS: usize = 1000;
/// Most fields of an input form.
pub const MAX_FIELDS: usize = 8;
/// Most buttons of a notification.
pub const MAX_BUTTONS: usize = 3;
/// Longest notification text in UTF-8 bytes.
pub const MAX_TEXT: usize = 4096;
/// Longest title, label, button label or placeholder in UTF-8 bytes.
pub const MAX_LABEL: usize = 256;
/// Longest pick item detail or field error in UTF-8 bytes.
pub const MAX_DETAIL: usize = 512;
/// Longest item, field, option or button id in UTF-8 bytes.
pub const MAX_ID: usize = 128;
/// Longest token in UTF-8 bytes.
pub const MAX_TOKEN: usize = 4096;
/// Most options of a choice field.
pub const MAX_OPTIONS: usize = 100;
/// Longest default text of a text field in UTF-8 bytes.
pub const MAX_DEFAULT_TEXT: usize = 64 * 1024;

/// A dialog to show.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Dialog {
    /// A searchable list to pick one or several items from.
    Pick(Pick),
    /// A small form.
    Input(Input),
    /// A message, optionally with buttons.
    Notification(Notification),
}

/// A searchable pick list.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Pick {
    /// Returned unchanged with the answer.
    pub token: String,
    /// Shown above the list.
    pub title: String,
    /// Placeholder of the search field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    /// The items, in the order they are shown.
    pub items: Vec<PickItem>,
    /// Whether several items can be picked.
    #[serde(default)]
    pub multiple: bool,
}

/// One item of a pick list.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct PickItem {
    /// Stable id, returned when the item is picked.
    pub id: String,
    /// Main text.
    pub label: String,
    /// Secondary text, shown dimmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// A small input form.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Input {
    /// Returned unchanged with the answer.
    pub token: String,
    /// Shown above the fields.
    pub title: String,
    /// The fields, in the order they are shown.
    pub fields: Vec<Field>,
}

/// One field of an input form.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Field {
    /// Key of the value in the answer.
    pub id: String,
    /// Shown next to the field.
    pub label: String,
    /// What the field takes.
    #[serde(flatten)]
    pub kind: FieldKind,
    /// Initial value: a string for text and choice fields, a number, or a boolean.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    /// Validation message shown under the field. Send the form again with it after an answer
    /// that the extension rejects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The kind of an input field.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum FieldKind {
    /// One line of text.
    Text {
        /// Shown while the field is empty.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
    },
    /// Several lines of text.
    Multiline,
    /// A number, optionally within bounds.
    Number {
        /// Smallest allowed value.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<f64>,
        /// Largest allowed value.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<f64>,
    },
    /// On or off.
    Checkbox,
    /// One of a few strings.
    Choice {
        /// The choices, in the order they are shown.
        options: Vec<String>,
    },
}

/// How a notification looks.
///
/// Since API 1.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Level {
    /// Neutral information.
    #[default]
    Info,
    /// Something needs attention.
    Warning,
    /// Something failed.
    Error,
}

/// A message, optionally with buttons.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Notification {
    /// Returned unchanged with the answer. Required when there are buttons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// How the notification looks.
    #[serde(default)]
    pub level: Level,
    /// The message.
    pub text: String,
    /// Up to [`MAX_BUTTONS`] buttons. Without buttons the notification needs no answer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<Button>,
}

/// A button of a notification.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Button {
    /// Returned when the button is pressed.
    pub id: String,
    /// Button text.
    pub label: String,
}

/// The user's answer to a dialog.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Answer {
    /// The dialog's token, unchanged.
    pub token: String,
    /// What the user did.
    pub response: Response,
}

/// What the user did with a dialog.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Response {
    /// Ids of the picked items, in list order. One id unless the list allows several.
    #[non_exhaustive]
    Picked {
        /// Picked item ids.
        ids: Vec<String>,
    },
    /// Values of a submitted form by field id: strings, numbers or booleans.
    #[non_exhaustive]
    Submitted {
        /// One value per field.
        values: BTreeMap<String, Value>,
    },
    /// A notification button.
    #[non_exhaustive]
    Button {
        /// Id of the button.
        id: String,
    },
    /// Closed without an answer, replaced by a newer dialog, or not shown.
    Cancelled,
}

/// Why a dialog was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogError(pub String);

impl fmt::Display for DialogError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "invalid dialog: {}", self.0)
    }
}

impl std::error::Error for DialogError {}

fn fail<T>(reason: impl Into<String>) -> Result<T, DialogError> {
    Err(DialogError(reason.into()))
}

/// A non-empty single line of at most `max` bytes.
fn line(text: &str, max: usize, what: &str) -> Result<(), DialogError> {
    if text.trim().is_empty() || text.len() > max || text.chars().any(char::is_control) {
        return fail(format!("{what} must be one line of 1 to {max} bytes"));
    }
    Ok(())
}

fn optional_line(text: Option<&String>, max: usize, what: &str) -> Result<(), DialogError> {
    text.map_or(Ok(()), |text| line(text, max, what))
}

fn id(text: &str, what: &str) -> Result<(), DialogError> {
    line(text, MAX_ID, what)
}

fn token(text: &str) -> Result<(), DialogError> {
    if text.len() > MAX_TOKEN {
        return fail(format!("the token is longer than {MAX_TOKEN} bytes"));
    }
    Ok(())
}

/// Text with line breaks: at most `max` bytes, no other control characters.
fn text_block(text: &str, max: usize, what: &str) -> Result<(), DialogError> {
    if text.trim().is_empty()
        || text.len() > max
        || text
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return fail(format!("{what} must be 1 to {max} bytes of text"));
    }
    Ok(())
}

fn unique<'a>(ids: impl Iterator<Item = &'a String>, what: &str) -> Result<(), DialogError> {
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            return fail(format!("{what} “{}” is used twice", shorten(id)));
        }
    }
    Ok(())
}

fn shorten(text: &str) -> String {
    text.chars().take(40).collect()
}

impl Dialog {
    /// The token the answer carries, `None` for a notification without buttons.
    pub fn token(&self) -> Option<&str> {
        match self {
            Self::Pick(pick) => Some(&pick.token),
            Self::Input(input) => Some(&input.token),
            Self::Notification(notification) if !notification.buttons.is_empty() => {
                notification.token.as_deref()
            }
            Self::Notification(_) => None,
        }
    }

    /// Whether the dialog waits for an answer (all but notifications without buttons).
    pub fn expects_answer(&self) -> bool {
        self.token().is_some()
    }

    /// Checks every limit of the dialog.
    ///
    /// # Errors
    /// Names the first broken rule.
    pub fn validate(&self) -> Result<(), DialogError> {
        match self {
            Self::Pick(pick) => pick.validate(),
            Self::Input(input) => input.validate(),
            Self::Notification(notification) => notification.validate(),
        }
    }
}

impl Pick {
    fn validate(&self) -> Result<(), DialogError> {
        token(&self.token)?;
        line(&self.title, MAX_LABEL, "the title")?;
        optional_line(self.placeholder.as_ref(), MAX_LABEL, "the placeholder")?;
        if self.items.is_empty() || self.items.len() > MAX_ITEMS {
            return fail(format!("a pick list has 1 to {MAX_ITEMS} items"));
        }
        for item in &self.items {
            id(&item.id, "an item id")?;
            line(&item.label, MAX_LABEL, "an item label")?;
            optional_line(item.detail.as_ref(), MAX_DETAIL, "an item detail")?;
        }
        unique(self.items.iter().map(|item| &item.id), "the item id")
    }
}

impl Input {
    pub(crate) fn validate(&self) -> Result<(), DialogError> {
        token(&self.token)?;
        line(&self.title, MAX_LABEL, "the title")?;
        if self.fields.is_empty() || self.fields.len() > MAX_FIELDS {
            return fail(format!("a form has 1 to {MAX_FIELDS} fields"));
        }
        for field in &self.fields {
            field.validate()?;
        }
        unique(self.fields.iter().map(|field| &field.id), "the field id")
    }
}

impl Field {
    fn validate(&self) -> Result<(), DialogError> {
        id(&self.id, "a field id")?;
        line(&self.label, MAX_LABEL, "a field label")?;
        optional_line(self.error.as_ref(), MAX_DETAIL, "a field error")?;
        let invalid_default = || {
            fail(format!(
                "the default of “{}” does not fit",
                shorten(&self.id)
            ))
        };
        match &self.kind {
            FieldKind::Text { placeholder } => {
                optional_line(placeholder.as_ref(), MAX_LABEL, "a placeholder")?;
                match &self.default {
                    Some(Value::String(text))
                        if text.len() <= MAX_DEFAULT_TEXT && !text.contains(['\n', '\r']) => {}
                    None => {}
                    Some(_) => return invalid_default(),
                }
            }
            FieldKind::Multiline => match &self.default {
                Some(Value::String(text)) if text.len() <= MAX_DEFAULT_TEXT => {}
                None => {}
                Some(_) => return invalid_default(),
            },
            FieldKind::Number { min, max } => {
                if min.is_some_and(|min| !min.is_finite())
                    || max.is_some_and(|max| !max.is_finite())
                    || min.zip(*max).is_some_and(|(min, max)| min > max)
                {
                    return fail(format!("the bounds of “{}” are invalid", shorten(&self.id)));
                }
                match &self.default {
                    Some(Value::Number(number)) => {
                        let value = number.as_f64().unwrap_or(f64::NAN);
                        if !number_fits(value, *min, *max) {
                            return invalid_default();
                        }
                    }
                    None => {}
                    Some(_) => return invalid_default(),
                }
            }
            FieldKind::Checkbox => {
                if !matches!(self.default, None | Some(Value::Bool(_))) {
                    return invalid_default();
                }
            }
            FieldKind::Choice { options } => {
                if options.is_empty() || options.len() > MAX_OPTIONS {
                    return fail(format!("a choice has 1 to {MAX_OPTIONS} options"));
                }
                for option in options {
                    line(option, MAX_LABEL, "an option")?;
                }
                unique(options.iter(), "the option")?;
                match &self.default {
                    Some(Value::String(choice)) if options.contains(choice) => {}
                    None => {}
                    Some(_) => return invalid_default(),
                }
            }
        }
        Ok(())
    }
}

/// Whether `value` is a finite number within the optional bounds.
pub fn number_fits(value: f64, min: Option<f64>, max: Option<f64>) -> bool {
    value.is_finite() && min.is_none_or(|min| value >= min) && max.is_none_or(|max| value <= max)
}

impl Notification {
    fn validate(&self) -> Result<(), DialogError> {
        text_block(&self.text, MAX_TEXT, "the text")?;
        if self.buttons.len() > MAX_BUTTONS {
            return fail(format!("a notification has at most {MAX_BUTTONS} buttons"));
        }
        for button in &self.buttons {
            id(&button.id, "a button id")?;
            line(&button.label, MAX_LABEL, "a button label")?;
        }
        unique(
            self.buttons.iter().map(|button| &button.id),
            "the button id",
        )?;
        match &self.token {
            Some(text) => token(text),
            None if self.buttons.is_empty() => Ok(()),
            None => fail("a notification with buttons needs a token"),
        }
    }
}

#[cfg(test)]
mod tests;
