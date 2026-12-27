//! Views drawn by the host from data that a session extension returns (`ui.views` capability).
//!
//! A package declares its views in `[[views]]` of its manifest. While at least one of them is
//! visible, the host keeps the package's session running and sends:
//!
//! - [`method::EVENTS`] with an [`EventBatch`]: visibility changes and the events the package
//!   subscribed to. Several changes are combined; only the newest project and active file are kept.
//! - [`method::RENDER`] with [`RenderParams`]: answer with a [`ViewModel`] for that view.
//! - [`method::ACTIVATE`] with [`ActivateParams`] after a click: answer with an [`Activation`].
//!
//! The host draws everything itself and manages focus, theme and keyboard. A package can ask for
//! a new render with [`crate::session::Notifier::refresh`]. The host only renders visible views
//! and at most every [`MIN_REFRESH_MS`] milliseconds per view.

mod build;
pub mod panel;

use serde::{Deserialize, Serialize};

/// Capability name in the session handshake.
pub const CAPABILITY: &str = "ui.views";
/// Capability of hosts that carry out [`HostAction::OpenUrl`].
///
/// Such hosts accept it also in answers to [`method::ACTIVATE`]. Serve it next to
/// [`CAPABILITY`] and send the action only when [`crate::session::Service::start`] received it:
/// older hosts reject such an answer.
pub const OPEN_URL_CAPABILITY: &str = "ui.open-url";
/// Shortest interval between two renders of one view after refresh requests.
pub const MIN_REFRESH_MS: u64 = 500;
/// Most views per package.
pub const MAX_VIEWS: usize = 8;
/// Most events in one batch. Older save events are dropped first.
pub const MAX_EVENTS: usize = 64;
/// Most tree items in one model, counted at every depth.
pub const MAX_ITEMS: usize = 2000;
/// Deepest tree nesting.
pub const MAX_DEPTH: usize = 8;
/// Longest status label in bytes.
pub const MAX_STATUS: usize = 48;
/// Longest tree label, description, tooltip or message in bytes.
pub const MAX_TEXT: usize = 256;

/// Request methods of the capability.
pub mod method {
    /// Deliver an [`super::EventBatch`].
    pub const EVENTS: &str = "ui.events";
    /// Render one view.
    pub const RENDER: &str = "ui.render";
    /// A click on a view or tree item.
    pub const ACTIVATE: &str = "ui.activate";
    /// Fetch a page of rows of a panel ([`super::panel::RowsParams`]).
    pub const PANEL_ROWS: &str = "ui.panel-rows";
    /// A row, header action or form of a panel was used ([`super::panel::EventParams`]).
    pub const PANEL_EVENT: &str = "ui.panel-event";
}

/// Event topics a package can subscribe to in its manifest (`events = [...]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum Topic {
    /// [`Event::Project`].
    Project,
    /// [`Event::ActiveFile`].
    ActiveFile,
    /// [`Event::Saved`].
    Saved,
}

/// Something that happened in the window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Event {
    /// A view was shown or hidden. Always delivered.
    #[non_exhaustive]
    Visibility {
        /// Manifest id of the view.
        view: String,
        /// Whether it is visible now.
        visible: bool,
    },
    /// The window's project changed. Sent once when the first view becomes visible.
    #[non_exhaustive]
    Project {
        /// Root folder, local path or `ssh://host/path`; `None` without a project.
        root: Option<String>,
        /// Whether the project lives on an SSH host. The extension runs locally and cannot
        /// read remote files directly.
        remote: bool,
    },
    /// The focused file changed. Sent once when the first view becomes visible.
    #[non_exhaustive]
    ActiveFile {
        /// Path of the file; `None` when no file editor has focus.
        path: Option<String>,
        /// Editor language key.
        language: Option<String>,
    },
    /// A file was saved.
    #[non_exhaustive]
    Saved {
        /// Path of the file.
        path: String,
    },
}

impl Event {
    /// The subscription that delivers this event, or `None` for visibility.
    pub const fn topic(&self) -> Option<Topic> {
        match self {
            Self::Visibility { .. } => None,
            Self::Project { .. } => Some(Topic::Project),
            Self::ActiveFile { .. } => Some(Topic::ActiveFile),
            Self::Saved { .. } => Some(Topic::Saved),
        }
    }
}

/// Parameters of [`method::EVENTS`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct EventBatch {
    /// Events in the order they happened.
    pub events: Vec<Event>,
    /// Whether older events were dropped to stay within [`MAX_EVENTS`].
    #[serde(default)]
    pub dropped: bool,
}

/// Parameters of [`method::RENDER`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct RenderParams {
    /// Manifest id of the view.
    pub view: String,
}

/// Parameters of [`method::ACTIVATE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct ActivateParams {
    /// Manifest id of the view.
    pub view: String,
    /// Clicked tree item, or `None` for a status item.
    #[serde(default)]
    pub item: Option<String>,
}

/// What a view shows. The kind must match the manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum ViewModel {
    /// A status bar item.
    Status {
        /// Short single-line label of at most [`MAX_STATUS`] bytes.
        label: String,
        /// Hover text.
        #[serde(default)]
        tooltip: Option<String>,
    },
    /// Hide the status item until the next render.
    Hidden,
    /// A panel in the sidebar with a list, a detail section and a form.
    Panel(Box<panel::PanelModel>),
    /// A tree in the sidebar.
    Tree {
        /// Top-level items.
        items: Vec<TreeItem>,
        /// Text shown when `items` is empty.
        #[serde(default)]
        empty: Option<String>,
    },
}

/// One tree row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct TreeItem {
    /// Stable id, unique within the model; sent back on click.
    pub id: String,
    /// Main text.
    pub label: String,
    /// Secondary text, shown dimmed after the label.
    #[serde(default)]
    pub description: Option<String>,
    /// Child rows.
    #[serde(default)]
    pub children: Vec<Self>,
    /// Whether the children start expanded.
    #[serde(default)]
    pub expanded: bool,
}

/// Answer to [`method::ACTIVATE`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Activation {
    /// Short message shown in the status bar.
    #[serde(default)]
    pub message: Option<String>,
    /// Render the view again right away.
    #[serde(default)]
    pub refresh: bool,
    /// Something for the host to do. Answers to [`method::PANEL_EVENT`] may carry every action,
    /// answers to [`method::ACTIVATE`] only [`HostAction::OpenUrl`]; others are rejected there.
    #[serde(default)]
    pub action: Option<HostAction>,
}

/// Longest path of a [`HostAction`] in bytes.
pub const MAX_ACTION_PATH: usize = 1024;
/// Longest tool id or text of a [`HostAction::EditorInput`] in bytes.
pub const MAX_ACTION_INPUT: usize = 1024;
/// Longest address of a [`HostAction::OpenUrl`] in bytes.
pub const MAX_ACTION_URL: usize = 2048;

/// What a view asks the host to do for the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum HostAction {
    /// Open a file of the project in an editor tab. `path` is absolute or relative to the
    /// project folder and must stay inside it.
    OpenFile {
        /// The file.
        path: String,
    },
    /// Run an input in the open custom editor tab of this extension that shows the file `path`
    /// (a path as for [`Self::OpenFile`]). The host checks that the tab belongs to the
    /// extension; without such a tab nothing happens and the user sees a message.
    EditorInput {
        /// The file of the tab.
        path: String,
        /// Only [`crate::editors::Input::Command`] and [`crate::editors::Input::Submit`] are
        /// accepted, with ids and texts of at most [`MAX_ACTION_INPUT`] bytes.
        input: crate::editors::Input,
    },
    /// Open a web page in the user's browser. Needs [`OPEN_URL_CAPABILITY`].
    OpenUrl {
        /// A complete `https://` address of at most [`MAX_ACTION_URL`] bytes, with everything
        /// but printable ASCII percent-encoded.
        url: String,
    },
}

impl HostAction {
    /// Checks the limits of this action.
    ///
    /// # Errors
    /// Names the broken rule.
    pub fn validate(&self) -> Result<(), &'static str> {
        let path = |path: &str| {
            valid_text(path, MAX_ACTION_PATH)
                .then_some(())
                .ok_or("invalid action path")
        };
        match self {
            Self::OpenFile { path: file } => path(file),
            Self::EditorInput { path: file, input } => {
                path(file)?;
                let fits = |text: &str| text.len() <= MAX_ACTION_INPUT;
                match input {
                    crate::editors::Input::Command { id } if fits(id) && !id.is_empty() => Ok(()),
                    crate::editors::Input::Submit { id, text, .. }
                        if fits(id) && fits(text) && !id.is_empty() =>
                    {
                        Ok(())
                    }
                    _ => Err("unsupported editor input"),
                }
            }
            Self::OpenUrl { url } => valid_url(url).then_some(()).ok_or("invalid action url"),
        }
    }
}

impl Activation {
    /// Checks the message and the action.
    ///
    /// # Errors
    /// Names the broken rule.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self
            .message
            .as_deref()
            .is_some_and(|text| !valid_text(text, MAX_TEXT))
        {
            return Err("invalid message");
        }
        self.action.as_ref().map_or(Ok(()), HostAction::validate)
    }
}

/// Whether `url` is a complete `https://` address without spaces or control characters.
fn valid_url(url: &str) -> bool {
    url.len() <= MAX_ACTION_URL
        && url.bytes().all(|byte| byte.is_ascii_graphic())
        && url
            .strip_prefix("https://")
            .is_some_and(|rest| !rest.is_empty() && !rest.starts_with(['/', '?', '#']))
}

/// Whether `text` is a nonempty single line of at most `max` bytes.
pub fn valid_text(text: &str, max: usize) -> bool {
    !text.trim().is_empty() && text.len() <= max && !text.chars().any(char::is_control)
}

impl ViewModel {
    /// Checks every limit of this model.
    ///
    /// # Errors
    /// Names the first broken rule.
    pub fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::Hidden => Ok(()),
            Self::Status { label, tooltip } => {
                if !valid_text(label, MAX_STATUS) {
                    return Err("invalid status label");
                }
                if tooltip
                    .as_deref()
                    .is_some_and(|text| !valid_text(text, MAX_TEXT))
                {
                    return Err("invalid tooltip");
                }
                Ok(())
            }
            Self::Panel(model) => model.validate(),
            Self::Tree { items, empty } => {
                if empty
                    .as_deref()
                    .is_some_and(|text| !valid_text(text, MAX_TEXT))
                {
                    return Err("invalid empty text");
                }
                let mut ids = std::collections::HashSet::new();
                let mut count = 0;
                validate_items(items, 1, &mut ids, &mut count)
            }
        }
    }
}

fn validate_items<'a>(
    items: &'a [TreeItem],
    depth: usize,
    ids: &mut std::collections::HashSet<&'a str>,
    count: &mut usize,
) -> Result<(), &'static str> {
    if depth > MAX_DEPTH {
        return Err("tree too deep");
    }
    for item in items {
        *count += 1;
        if *count > MAX_ITEMS {
            return Err("too many tree items");
        }
        if !valid_text(&item.id, MAX_TEXT) || !ids.insert(&item.id) {
            return Err("tree item ids must be unique single lines");
        }
        if !valid_text(&item.label, MAX_TEXT)
            || item
                .description
                .as_deref()
                .is_some_and(|text| !valid_text(text, MAX_TEXT))
        {
            return Err("invalid tree item text");
        }
        validate_items(&item.children, depth + 1, ids, count)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, children: Vec<TreeItem>) -> TreeItem {
        TreeItem {
            id: id.into(),
            label: id.into(),
            description: None,
            children,
            expanded: false,
        }
    }

    #[test]
    fn models_respect_their_limits() {
        let status = |label: &str| ViewModel::Status {
            label: label.into(),
            tooltip: None,
        };
        assert!(status("12 files").validate().is_ok());
        assert!(status("").validate().is_err());
        assert!(status("two\nlines").validate().is_err());
        assert!(status(&"x".repeat(MAX_STATUS + 1)).validate().is_err());
        let tree = |items| ViewModel::Tree { items, empty: None };
        assert!(
            tree(vec![item("a", vec![item("b", Vec::new())])])
                .validate()
                .is_ok()
        );
        assert!(
            tree(vec![item("a", vec![item("a", Vec::new())])])
                .validate()
                .is_err()
        );
        let mut deep = item("leaf", Vec::new());
        for level in 0..MAX_DEPTH {
            deep = item(&level.to_string(), vec![deep]);
        }
        assert!(tree(vec![deep]).validate().is_err());
        let wide = (0..=MAX_ITEMS)
            .map(|id| item(&id.to_string(), Vec::new()))
            .collect();
        assert!(tree(wide).validate().is_err());
    }

    #[test]
    fn host_actions_are_bounded_and_old_answers_still_parse() -> Result<(), serde_json::Error> {
        let old: Activation = serde_json::from_str(r#"{"message":"Done","refresh":true}"#)?;
        assert_eq!(old.action, None);
        let open = |path: &str| HostAction::OpenFile { path: path.into() };
        assert!(open("src/main.rs").validate().is_ok());
        assert!(open("").validate().is_err());
        assert!(open("a\nb").validate().is_err());
        assert!(open(&"x".repeat(MAX_ACTION_PATH + 1)).validate().is_err());
        let input = |input| HostAction::EditorInput {
            path: "a.db".into(),
            input,
        };
        let command = |id: &str| crate::editors::Input::Command { id: id.into() };
        assert!(input(command("table:users")).validate().is_ok());
        assert!(input(command("")).validate().is_err());
        assert!(input(crate::editors::Input::Undo).validate().is_err());
        let wire = serde_json::to_string(&input(command("x")))?;
        assert_eq!(
            serde_json::from_str::<HostAction>(&wire)?,
            input(command("x"))
        );
        let url = |url: &str| HostAction::OpenUrl { url: url.into() };
        assert!(
            url("https://github.com/cresohq/cresoedit")
                .validate()
                .is_ok()
        );
        for refused in [
            "",
            "https://",
            "https:///path",
            "http://github.com",
            "file:///etc/passwd",
            "github.com",
            "https://git hub.com",
            "https://github.com/a\nb",
        ] {
            assert!(url(refused).validate().is_err(), "{refused:?}");
        }
        let long = format!("https://a.example/{}", "x".repeat(MAX_ACTION_URL));
        assert!(url(&long).validate().is_err());
        let wire = serde_json::to_string(&url("https://a.example"))?;
        assert_eq!(wire, r#"{"type":"open_url","url":"https://a.example"}"#);
        let answer = Activation {
            action: Some(open("a")),
            ..Activation::default()
        };
        assert!(answer.validate().is_ok());
        Ok(())
    }
}
