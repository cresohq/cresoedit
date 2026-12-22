//! Setup tools of the `cresoedit` MCP server: an agent reads CresoEdit's settings, opens the
//! Settings modal, and proposes changes the user confirms in one dialog.
//!
//! Everything here is pure: reading a `propose_changes` call into typed requests (shape only;
//! whether a key, extension, or task exists is checked by the UI against the live state) and
//! formatting the per-change result. Nothing changes without the user's confirmation.

mod mcp_server;

use serde_json::{Map, Value, json};

pub use mcp_server::{McpEnvRequest, McpServerScope};

/// Read-only tool returning current settings by section or key.
pub const TOOL_GET_SETTINGS: &str = "get_settings";

/// Read-only tool opening the Settings modal at a section.
pub const TOOL_OPEN_SETTINGS: &str = "open_settings";

/// Write tool proposing changes for the user to confirm. Never approved automatically.
pub const TOOL_PROPOSE_CHANGES: &str = "propose_changes";

/// Most changes in one proposal.
pub const MAX_CHANGES: usize = 50;

/// Longest text field (prompt, command, snippet body) in UTF-8 bytes.
pub const MAX_TEXT_BYTES: usize = 32 * 1024;

/// Instructions added to the server's `initialize` answer when proposing changes is on.
pub const SETUP_INSTRUCTIONS: &str = concat!(
    "When the user asks you to set up or change CresoEdit itself (settings, theme, keyboard ",
    "shortcuts, extensions, snippets, chat skills, agent accounts, tasks, routines, Creso Pilot), ",
    "read the current values with `get_settings`, then call `propose_changes` once with every ",
    "change. CresoEdit shows them to the user in one dialog and applies only what the user ",
    "checks; the result tells you per change whether it was applied, rejected, or failed. ",
    "Security-sensitive settings (Remote Companion, Git identity, permissions, MCP servers, ",
    "environment variables, secrets, updates) cannot be proposed."
);

/// [`SETUP_INSTRUCTIONS`] for chats that may also propose new MCP servers.
pub const SETUP_INSTRUCTIONS_WITH_MCP_SERVERS: &str = concat!(
    "When the user asks you to set up or change CresoEdit itself (settings, theme, keyboard ",
    "shortcuts, extensions, snippets, chat skills, agent accounts, tasks, routines, Creso Pilot, ",
    "new MCP servers), read the current values with `get_settings`, then call `propose_changes` ",
    "once with every change. CresoEdit shows them to the user in one dialog and applies only what ",
    "the user checks; the result tells you per change whether it was applied, rejected, or failed. ",
    "You can add a new MCP server with an `mcp_server` change, but never change or remove an ",
    "existing one, and never send a secret's value: declare the secret variable by name and the ",
    "user enters the value in Settings. Other security-sensitive settings (Remote Companion, Git ",
    "identity, permissions, environment variables, secrets, updates) cannot be proposed."
);

/// The setup instructions for a chat; `mcp_servers` when it may propose new MCP servers.
#[must_use]
pub const fn setup_instructions(mcp_servers: bool) -> &'static str {
    if mcp_servers {
        SETUP_INSTRUCTIONS_WITH_MCP_SERVERS
    } else {
        SETUP_INSTRUCTIONS
    }
}

/// What a change does to a list item (snippet, skill, account, task, routine).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditAction {
    /// Adds a new item.
    Create,
    /// Changes an existing item.
    Change,
    /// Deletes an existing item.
    Delete,
}

/// What a change does to an extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtensionAction {
    /// Installs it from the official catalog.
    Install,
    /// Removes it.
    Uninstall,
    /// Turns it on.
    Enable,
    /// Turns it off.
    Disable,
}

/// One proposed change, checked for shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeRequest {
    /// A `config.toml` setting (dotted key) and its new value.
    Setting {
        /// Dotted key such as `theme_id` or `terminal.font_size`.
        key: String,
        /// New value.
        value: Value,
    },
    /// Switch the keymap preset (`default` or `emacs`).
    KeymapPreset {
        /// Preset id.
        preset: String,
    },
    /// Set (`Some`, empty = unbound) or reset (`None`) the keys of one shortcut action.
    Keybinding {
        /// Shortcut action id.
        action: String,
        /// New keys; `None` goes back to the default keys.
        keys: Option<Vec<String>>,
    },
    /// Install, remove, enable, or disable an extension.
    Extension {
        /// Extension id.
        id: String,
        /// What to do.
        action: ExtensionAction,
    },
    /// Set (`Some`) or reset (`None`) one extension setting.
    ExtensionSetting {
        /// Extension id.
        id: String,
        /// Setting id of the extension.
        key: String,
        /// New value.
        value: Option<Value>,
    },
    /// Create, change, or delete a user snippet.
    Snippet {
        /// What to do.
        action: EditAction,
        /// Language id (`rust`, `python`, …).
        language: String,
        /// Snippet name.
        name: String,
        /// Completion trigger.
        prefix: Option<String>,
        /// Body with tab stops (`$1`).
        body: Option<String>,
        /// Description next to the completion.
        description: Option<String>,
    },
    /// Create or change a chat skill (`/skill name`).
    Skill {
        /// What to do.
        action: EditAction,
        /// Skill name.
        name: String,
        /// Text the skill inserts.
        text: String,
    },
    /// Create or change an agent account profile.
    AgentProfile {
        /// What to do.
        action: EditAction,
        /// Provider of a new profile.
        provider: Option<String>,
        /// Id of the profile to change.
        id: Option<String>,
        /// Display name.
        label: Option<String>,
        /// Make it the provider's active profile.
        active: Option<bool>,
    },
    /// Create or change a project task.
    Task {
        /// What to do.
        action: EditAction,
        /// Task name (the one to change for `change`).
        name: String,
        /// New name when renaming.
        new_name: Option<String>,
        /// Shell command.
        command: Option<String>,
        /// Working folder relative to the project root.
        cwd: Option<String>,
    },
    /// Create or change a routine of the project.
    Routine {
        /// What to do.
        action: EditAction,
        /// Id of the routine to change.
        id: Option<String>,
        /// Name.
        name: Option<String>,
        /// Prompt each run sends.
        prompt: Option<String>,
        /// Schedule in the agent form (see `creso_pilot::routine::agent_input`).
        schedule: Option<Value>,
        /// `project` or `worktree`.
        folder: Option<String>,
        /// Run once after missed times.
        catch_up: Option<bool>,
        /// `{provider, profile_id, model}` of the runs.
        agent: Option<Value>,
    },
    /// A Creso Pilot setting of the project.
    Pilot {
        /// Setting key.
        key: String,
        /// New value.
        value: Value,
    },
    /// Add a new command-based MCP server (only while the user allows it).
    McpServer {
        /// Name the agent knows the server by.
        key: String,
        /// Program to start.
        command: String,
        /// Its arguments.
        args: Vec<String>,
        /// Its environment variables; secrets without a value.
        env: Vec<McpEnvRequest>,
        /// Where it applies.
        scope: McpServerScope,
    },
}

impl ChangeRequest {
    /// Area shown in the dialog.
    #[must_use]
    pub const fn area(&self) -> &'static str {
        match self {
            Self::Setting { .. } => "Setting",
            Self::KeymapPreset { .. } | Self::Keybinding { .. } => "Keyboard shortcut",
            Self::Extension { .. } | Self::ExtensionSetting { .. } => "Extension",
            Self::Snippet { .. } => "Snippet",
            Self::Skill { .. } => "Chat skill",
            Self::AgentProfile { .. } => "Agent account",
            Self::Task { .. } => "Task",
            Self::Routine { .. } => "Routine",
            Self::Pilot { .. } => "Creso Pilot",
            Self::McpServer { .. } => "MCP server",
        }
    }
}

/// Reads the `changes` of a `propose_changes` call; each entry is a request or why it is
/// malformed.
///
/// # Errors
///
/// Returns a message when `changes` is missing, empty, or too long.
pub fn parse_changes(arguments: &Value) -> Result<Vec<Result<ChangeRequest, String>>, String> {
    let changes = arguments
        .get("changes")
        .and_then(Value::as_array)
        .filter(|changes| !changes.is_empty())
        .ok_or("`changes` must be a non-empty list of change objects.")?;
    if changes.len() > MAX_CHANGES {
        return Err(format!("Propose at most {MAX_CHANGES} changes at once."));
    }
    Ok(changes.iter().map(parse_change).collect())
}

/// Reads one change object.
fn parse_change(change: &Value) -> Result<ChangeRequest, String> {
    let fields = Fields(change.as_object().ok_or("Each change must be an object.")?);
    let kind = fields.required("type")?;
    match kind.as_str() {
        "setting" => Ok(ChangeRequest::Setting {
            key: fields.required("key")?,
            value: fields.value("value")?,
        }),
        "keybinding" => parse_keybinding(&fields),
        "extension" => parse_extension(&fields),
        "snippet" => {
            let action = fields.action(&["create", "change", "delete"])?;
            Ok(ChangeRequest::Snippet {
                action,
                language: fields.required("language")?,
                name: fields.required("name")?,
                prefix: fields.text("prefix")?,
                body: fields.text("body")?,
                description: fields.text("description")?,
            })
        }
        "skill" => Ok(ChangeRequest::Skill {
            action: fields.action(&["create", "change"])?,
            name: fields.required("name")?,
            text: fields.required("text")?,
        }),
        "agent_profile" => Ok(ChangeRequest::AgentProfile {
            action: fields.action(&["create", "change"])?,
            provider: fields.text("provider")?,
            id: fields.text("id")?,
            label: fields.text("label")?,
            active: fields.flag("active")?,
        }),
        "task" => Ok(ChangeRequest::Task {
            action: fields.action(&["create", "change"])?,
            name: fields.required("name")?,
            new_name: fields.text("new_name")?,
            command: fields.text("command")?,
            cwd: fields.text("cwd")?,
        }),
        "routine" => Ok(ChangeRequest::Routine {
            action: fields.action(&["create", "change"])?,
            id: fields.text("id")?,
            name: fields.text("name")?,
            prompt: fields.text("prompt")?,
            schedule: fields.0.get("schedule").cloned(),
            folder: fields.text("folder")?,
            catch_up: fields.flag("catch_up")?,
            agent: fields.0.get("agent").cloned(),
        }),
        "pilot" => Ok(ChangeRequest::Pilot {
            key: fields.required("key")?,
            value: fields.value("value")?,
        }),
        "mcp_server" => mcp_server::parse(&fields),
        other => Err(format!(
            "Unknown change type `{other}`. Types: setting, keybinding, extension, snippet, skill, agent_profile, task, routine, pilot."
        )),
    }
}

fn parse_keybinding(fields: &Fields<'_>) -> Result<ChangeRequest, String> {
    if let Some(preset) = fields.text("preset")? {
        return Ok(ChangeRequest::KeymapPreset { preset });
    }
    let action = fields.required("action")?;
    if fields.flag("reset")? == Some(true) {
        return Ok(ChangeRequest::Keybinding { action, keys: None });
    }
    let keys = fields
        .0
        .get("keys")
        .and_then(Value::as_array)
        .ok_or("A keybinding change needs `keys` (a list, empty to unbind), `reset: true`, or `preset`.")?
        .iter()
        .map(|key| {
            key.as_str()
                .map(|key| key.trim().to_owned())
                .filter(|key| !key.is_empty())
                .ok_or_else(|| String::from("Every entry of `keys` must be a keystroke such as `cmd-shift-p`."))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ChangeRequest::Keybinding {
        action,
        keys: Some(keys),
    })
}

fn parse_extension(fields: &Fields<'_>) -> Result<ChangeRequest, String> {
    let id = fields.required("id")?;
    let action = fields.required("action")?;
    let action = match action.as_str() {
        "install" => ExtensionAction::Install,
        "uninstall" => ExtensionAction::Uninstall,
        "enable" => ExtensionAction::Enable,
        "disable" => ExtensionAction::Disable,
        "setting" => {
            let value = fields
                .0
                .get("value")
                .cloned()
                .filter(|value| !value.is_null());
            return Ok(ChangeRequest::ExtensionSetting {
                id,
                key: fields.required("key")?,
                value,
            });
        }
        other => {
            return Err(format!(
                "Unknown extension action `{other}`: use install, uninstall, enable, disable, or setting."
            ));
        }
    };
    Ok(ChangeRequest::Extension { id, action })
}

/// The fields of one change object.
struct Fields<'a>(&'a Map<String, Value>);

/// Refuses a text field longer than [`MAX_TEXT_BYTES`].
fn check_length(key: &str, text: &str) -> Result<(), String> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(format!(
            "`{key}` is longer than {} KiB.",
            MAX_TEXT_BYTES / 1024
        ));
    }
    Ok(())
}

impl Fields<'_> {
    fn text(&self, key: &str) -> Result<Option<String>, String> {
        match self.0.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => check_length(key, text).map(|()| Some(text.clone())),
            Some(_) => Err(format!("`{key}` must be a string.")),
        }
    }

    fn required(&self, key: &str) -> Result<String, String> {
        self.text(key)?
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(|| format!("`{key}` is required."))
    }

    fn value(&self, key: &str) -> Result<Value, String> {
        self.0
            .get(key)
            .cloned()
            .ok_or_else(|| format!("`{key}` is required."))
    }

    fn flag(&self, key: &str) -> Result<Option<bool>, String> {
        match self.0.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Bool(flag)) => Ok(Some(*flag)),
            Some(_) => Err(format!("`{key}` must be true or false.")),
        }
    }

    fn action(&self, allowed: &[&str]) -> Result<EditAction, String> {
        let action = self.required("action")?;
        if !allowed.contains(&action.as_str()) {
            return Err(format!("`action` must be one of: {}.", allowed.join(", ")));
        }
        Ok(match action.as_str() {
            "create" => EditAction::Create,
            "delete" => EditAction::Delete,
            _ => EditAction::Change,
        })
    }
}

/// What happened to one proposed change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeStatus {
    /// The user applied it.
    Applied,
    /// The user unchecked it or rejected the proposal.
    Rejected,
    /// The user applied it but it could not be carried out.
    Failed,
    /// Refused before the dialog opened (unknown key, wrong type, protected area, …).
    Invalid,
}

impl ChangeStatus {
    /// Stable wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::Rejected => "rejected",
            Self::Failed => "failed",
            Self::Invalid => "invalid",
        }
    }
}

/// Result of one proposed change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeOutcome {
    /// What happened.
    pub status: ChangeStatus,
    /// Why it failed or was invalid, or a note on what was applied.
    pub detail: Option<String>,
}

impl ChangeOutcome {
    /// An outcome with a detail text.
    #[must_use]
    pub fn new(status: ChangeStatus, detail: impl Into<String>) -> Self {
        Self {
            status,
            detail: Some(detail.into()),
        }
    }

    /// An outcome without detail.
    #[must_use]
    pub const fn plain(status: ChangeStatus) -> Self {
        Self {
            status,
            detail: None,
        }
    }
}

/// JSON returned to the agent: one result per change, in the order proposed.
#[must_use]
pub fn outcomes_json(outcomes: &[ChangeOutcome]) -> Value {
    let count = |status| {
        outcomes
            .iter()
            .filter(|outcome| outcome.status == status)
            .count()
    };
    json!({
        "applied": count(ChangeStatus::Applied),
        "rejected": count(ChangeStatus::Rejected),
        "failed": count(ChangeStatus::Failed),
        "invalid": count(ChangeStatus::Invalid),
        "results": outcomes
            .iter()
            .enumerate()
            .map(|(index, outcome)| {
                let mut entry = json!({ "index": index, "status": outcome.status.as_str() });
                if let (Some(detail), Some(object)) = (&outcome.detail, entry.as_object_mut()) {
                    object.insert(String::from("detail"), json!(detail));
                }
                entry
            })
            .collect::<Vec<_>>(),
    })
}

/// The `propose_changes` descriptor for `tools/list`; `mcp_servers` adds the `mcp_server`
/// change for chats that may propose new MCP servers.
#[must_use]
pub fn tool_definitions(mcp_servers: bool) -> Vec<Value> {
    let mut types = vec![
        "setting",
        "keybinding",
        "extension",
        "snippet",
        "skill",
        "agent_profile",
        "task",
        "routine",
        "pilot",
    ];
    let mut description = String::from(PROPOSE_DESCRIPTION);
    if mcp_servers {
        types.push("mcp_server");
        description.push_str(mcp_server::DESCRIPTION);
    }
    vec![json!({
        "name": TOOL_PROPOSE_CHANGES,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": {
                "changes": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": MAX_CHANGES,
                    "items": {
                        "type": "object",
                        "properties": {
                            "type": { "type": "string", "enum": types },
                        },
                        "required": ["type"],
                    },
                },
                "reason": {
                    "type": "string",
                    "description": "One sentence shown to the user above the changes.",
                },
            },
            "required": ["changes"],
            "additionalProperties": false,
        },
        "annotations": {
            "readOnlyHint": false,
            "destructiveHint": false,
            "idempotentHint": false,
            "openWorldHint": false,
        },
    })]
}

/// The `propose_changes` description without the `mcp_server` change.
const PROPOSE_DESCRIPTION: &str = concat!(
    "Propose changes to CresoEdit's own setup. CresoEdit shows all of them in one dialog; ",
    "the user checks which to apply. Returns per change: applied, rejected, failed, or invalid (with the reason). ",
    "Change objects by `type`: ",
    "setting {key, value}: key is the config.toml key as named inside a get_settings section (`font_size`, `soft_wrap`; not `font.font_size`), dotted only for nested values (`terminal.font_size`); ",
    "keybinding {preset: \"default\"|\"emacs\"} or {action (shortcut id), keys: [\"cmd-shift-p\"] (empty list unbinds)} or {action, reset: true}; ",
    "extension {id, action: install|uninstall|enable|disable} (official catalog only) or {id, action: \"setting\", key, value (null resets)}; ",
    "snippet {action: create|change|delete, language, name, prefix, body, description}; ",
    "skill {action: create|change, name, text}; ",
    "agent_profile {action: \"create\", provider, label} or {action: \"change\", id, label, active}; ",
    "task {action: create|change, name, new_name, command, cwd}; ",
    "routine {action: create|change, id (for change), name, prompt, schedule {repeat: daily|weekdays|weekly|monthly|custom, time: \"HH:MM\", every, unit: days|weeks|months|years, weekdays: [\"mon\"], month_day, start: \"YYYY-MM-DD\", ends: \"never\"|{on}|{after_runs}}, folder: project|worktree, catch_up, agent {provider, profile_id, model}}; ",
    "pilot {key, value} (pickup_label, base_branch, finish: open_pr, merged_remote_branch, retry_minutes, notifications, max_parallel, checks_one_at_a_time)."
);

/// Descriptors of `get_settings` and `open_settings` (read-only tools).
#[must_use]
pub fn readonly_tool_definitions(sections: &[&str], readonly: &Value) -> Vec<Value> {
    vec![
        json!({
            "name": TOOL_GET_SETTINGS,
            "description": format!(
                "Read CresoEdit's current settings (config.toml keys and values) by section, or single dotted keys. Sections: {}; plus keybindings, skills, extensions, agent_profiles, tasks, routines, pilot, snippets. Settings come grouped as {{section: {{key: value}}}}; the key inside the section is the setting key to propose (`font_size`, not `font.font_size`). Security-sensitive settings are left out.",
                sections.join(", ")
            ),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "section": {
                        "type": "string",
                        "description": "Section to read. Without it and without keys, every settings section is returned.",
                    },
                    "keys": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Dotted config keys to read, for example `terminal.font_size`.",
                    },
                },
                "additionalProperties": false,
            },
            "annotations": readonly,
        }),
        json!({
            "name": TOOL_OPEN_SETTINGS,
            "description": "Open CresoEdit's Settings at a page so the user can look or change something themselves. Pages: editor, appearance, files, shortcuts, profiles, tasks, environments, git, terminal, providers, mcp_servers, agents, delegation, pilot, skills, remote, speech, extensions, application.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "section": { "type": "string", "description": "Page to open." },
                },
                "required": ["section"],
                "additionalProperties": false,
            },
            "annotations": readonly,
        }),
    ]
}

/// The optional `reason` line of a proposal, trimmed and capped.
#[must_use]
pub fn proposal_reason(arguments: &Value) -> Option<String> {
    let reason = arguments.get("reason")?.as_str()?.trim();
    if reason.is_empty() {
        return None;
    }
    Some(reason.chars().take(300).collect())
}

#[cfg(test)]
mod tests;
