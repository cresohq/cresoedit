//! A checked change, ready to show in the dialog and to apply.

use creso_agents::ProviderId;
use creso_agents::creso_mcp::setup::ExtensionAction;
use creso_core::KeymapPreset;
use creso_core::user_mcp::UserMcpServer;
use creso_pilot::routine::Routine;
use creso_projects::ProjectTask;
use serde_json::Value;

/// One row of the dialog with what applying it does.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PlannedChange {
    /// Area shown in the row (`Setting`, `Task`, …).
    pub(crate) area: &'static str,
    /// What changes (`theme_id`, the task name, …).
    pub(crate) title: String,
    /// The current value, `None` for something new.
    pub(crate) old: Option<String>,
    /// The new value, in full for commands and prompts.
    pub(crate) new: String,
    /// A warning shown under the row (native code, Full Auto).
    pub(crate) note: Option<String>,
    pub(crate) edit: Edit,
}

/// What applying a change does.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Edit {
    /// A change of `config.toml`.
    Config(ConfigEdit),
    /// An extension install, removal, or switch.
    Extension { id: String, action: ExtensionAction },
    /// A user snippet file change.
    Snippet(SnippetEdit),
    /// An agent account profile change.
    Profile(ProfileEdit),
    /// A project task change.
    Task(TaskEdit),
    /// A routine to add or replace.
    Routine(Box<Routine>),
    /// A Pilot setting.
    Pilot { key: String, value: Value },
}

/// A change of the app config.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ConfigEdit {
    Setting {
        key: String,
        value: Value,
    },
    KeymapPreset(KeymapPreset),
    /// New keys of a shortcut; `None` goes back to the defaults.
    Keybinding {
        action: String,
        keys: Option<Vec<String>>,
    },
    ExtensionSetting {
        id: String,
        key: String,
        value: Option<Value>,
    },
    /// A chat skill; `original` is the replaced skill (name, text).
    Skill {
        name: String,
        text: String,
        original: Option<(String, String)>,
    },
    /// A new MCP server, as Settings → MCP Servers → Add server saves it.
    McpServer(UserMcpServer),
}

/// A user snippet in `<snippets dir>/<language>.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SnippetEdit {
    /// Snippet language id (file stem), such as `rust`.
    pub(crate) language: String,
    pub(crate) name: String,
    /// `None` deletes the snippet.
    pub(crate) entry: Option<SnippetEntry>,
}

/// The fields of one snippet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SnippetEntry {
    pub(crate) prefix: String,
    pub(crate) body: String,
    pub(crate) description: Option<String>,
}

/// An agent account profile change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProfileEdit {
    Create {
        provider: ProviderId,
        label: String,
    },
    Change {
        id: String,
        label: Option<String>,
        make_active: bool,
    },
}

/// A project task to add or replace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TaskEdit {
    /// Name of the task it replaces, `None` to add it.
    pub(crate) replaces: Option<String>,
    pub(crate) task: ProjectTask,
}
