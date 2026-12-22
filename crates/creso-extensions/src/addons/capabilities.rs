//! What a native extension says it can do (`[capabilities]` in `extension.toml`), and what its
//! manifest implies anyway, in words for the trust dialog and the Extensions list.
//!
//! Native extensions run with the user's permissions: the declaration is information, not
//! enforcement. Nothing here is read until a dialog or an extension's details are shown.

use serde::Deserialize;

use super::settings::SettingType;
use super::{AddonError, AddonManifest};

/// Longest reason text in UTF-8 bytes.
const MAX_REASON: usize = 100;
/// Most entries of a list value, such as the programs an extension starts.
const MAX_ENTRIES: usize = 8;
/// Longest list entry in UTF-8 bytes.
const MAX_ENTRY: usize = 64;

/// Shown with every native extension: the declaration is not enforced.
pub const NOT_SANDBOXED: &str = "Native extensions are not sandboxed: they run with your user permissions, and what they declare is not enforced.";

/// One declared capability: `true`/`false`, a short reason, or a list such as program names.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Declared {
    /// Declared without details; `false` is the same as leaving it out.
    Flag(bool),
    /// A short reason, for example `"api.github.com"`.
    Reason(String),
    /// Several entries, for example `["gh", "git"]`.
    List(Vec<String>),
}

impl Declared {
    /// The details as entries; `None` for `false`.
    fn entries(&self) -> Option<Vec<String>> {
        match self {
            Self::Flag(false) => None,
            Self::Flag(true) => Some(Vec::new()),
            Self::Reason(reason) => Some(vec![reason.clone()]),
            Self::List(list) => Some(list.clone()),
        }
    }

    fn validate(&self) -> Result<(), &'static str> {
        let invalid = |text: &String, max| {
            text.trim().is_empty() || text.len() > max || text.chars().any(char::is_control)
        };
        match self {
            Self::Reason(reason) if invalid(reason, MAX_REASON) => {
                Err("use one line of 1 to 100 bytes")
            }
            Self::List(list)
                if list.is_empty()
                    || list.len() > MAX_ENTRIES
                    || list.iter().any(|entry| invalid(entry, MAX_ENTRY)) =>
            {
                Err("list 1 to 8 entries of 1 to 64 bytes each")
            }
            Self::Flag(_) | Self::Reason(_) | Self::List(_) => Ok(()),
        }
    }
}

/// The `[capabilities]` table of `extension.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Capabilities {
    /// Other programs it starts, for example `["gh"]`.
    #[serde(default)]
    pub processes: Option<Declared>,
    /// Network access, for example `"api.github.com"`.
    #[serde(default)]
    pub network: Option<Declared>,
    /// Files it reads or writes besides the opened document.
    #[serde(default)]
    pub files: Option<Declared>,
    /// Stored secrets such as tokens.
    #[serde(default)]
    pub secrets: Option<Declared>,
}

impl Capabilities {
    const fn fields(&self) -> [(CapabilityKind, Option<&Declared>); 4] {
        [
            (CapabilityKind::Processes, self.processes.as_ref()),
            (CapabilityKind::Network, self.network.as_ref()),
            (CapabilityKind::Files, self.files.as_ref()),
            (CapabilityKind::Secrets, self.secrets.as_ref()),
        ]
    }

    /// Checks the lengths and shapes of every value.
    ///
    /// # Errors
    /// Names the first invalid field, for example `capabilities.network`.
    pub(super) fn validate(&self) -> Result<(), AddonError> {
        for (kind, value) in self.fields() {
            if let Some(Err(reason)) = value.map(Declared::validate) {
                return Err(super::manifest::field(
                    format!("capabilities.{}", kind.key()),
                    reason,
                ));
            }
        }
        Ok(())
    }
}

/// A kind of access an extension can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CapabilityKind {
    /// Starts other programs.
    Processes,
    /// Uses the network.
    Network,
    /// Reads or writes files besides the opened document.
    Files,
    /// Uses stored secrets.
    Secrets,
}

impl CapabilityKind {
    /// The key in `[capabilities]`.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Processes => "processes",
            Self::Network => "network",
            Self::Files => "files",
            Self::Secrets => "secrets",
        }
    }

    /// Plain-language label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Processes => "Starts other programs",
            Self::Network => "Uses the network",
            Self::Files => "Reads or writes other files",
            Self::Secrets => "Uses stored secrets",
        }
    }
}

/// One thing an extension can do, declared or implied by its manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capability {
    /// What kind of access.
    pub kind: CapabilityKind,
    /// Reasons or entries, possibly empty.
    pub details: Vec<String>,
    /// Shown although the manifest did not declare it.
    pub implied: bool,
}

impl Capability {
    /// One line such as `Starts other programs: gh, git`.
    pub fn describe(&self) -> String {
        let mut line = self.kind.label().to_owned();
        if !self.details.is_empty() {
            line.push_str(": ");
            line.push_str(&self.details.join(", "));
        }
        if self.implied {
            line.push_str(" (not declared)");
        }
        line
    }

    /// Whether `self` asks for something `previous` did not: a new kind, a new declared entry,
    /// or `true` where entries were listed. Implied details only count by their kind.
    fn adds_to(&self, previous: &[Self]) -> bool {
        let Some(old) = previous.iter().find(|old| old.kind == self.kind) else {
            return true;
        };
        if old.implied || self.implied || old.details.is_empty() {
            // Implied details are CresoEdit's wording; `true` before already covered anything.
            return false;
        }
        // `true` now covers more than the listed entries did.
        self.details.is_empty()
            || self
                .details
                .iter()
                .any(|entry| !old.details.contains(entry))
    }
}

/// Why an update asks for trust again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustChange {
    /// The installed version did not run native code.
    BecomesNative,
    /// The installed version declared its capabilities; this one does not.
    StopsDeclaring,
    /// It declares capabilities the installed version did not.
    MoreCapabilities,
    /// Its commands receive or change more of the open file.
    MoreAccess,
}

impl TrustChange {
    /// The sentence at the top of the trust dialog.
    pub const fn message(self) -> &'static str {
        match self {
            Self::BecomesNative => {
                "This version runs as a program with your user permissions; the installed one did not."
            }
            Self::StopsDeclaring => {
                "This version no longer declares what it can do; the installed one did."
            }
            Self::MoreCapabilities => {
                "This version can do more than the installed one (marked NEW)."
            }
            Self::MoreAccess => {
                "Commands of this version can read or edit more of the open file than those of the installed one."
            }
        }
    }
}

/// What the capability section of a native extension says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapabilityReport {
    /// Not a native extension: it never runs a program of its own.
    NotNative,
    /// Native, and the manifest has no `[capabilities]` table (only implied items, if any).
    Undeclared(Vec<Capability>),
    /// Native with a `[capabilities]` table, plus implied items.
    Declared(Vec<Capability>),
}

impl CapabilityReport {
    /// The capabilities, declared and implied.
    pub fn items(&self) -> &[Capability] {
        match self {
            Self::NotNative => &[],
            Self::Undeclared(items) | Self::Declared(items) => items,
        }
    }

    /// The closing line: no declaration at all, or a declaration of nothing.
    pub const fn summary(&self) -> Option<&'static str> {
        match self {
            Self::Undeclared(_) => Some("Does not declare what else it can do."),
            Self::Declared(items) if items.is_empty() => {
                Some("Declares no access beyond the opened document.")
            }
            Self::NotNative | Self::Declared(_) => None,
        }
    }

    /// One line per capability, then the [`Self::summary`] if any.
    pub fn lines(&self) -> Vec<String> {
        self.items()
            .iter()
            .map(Capability::describe)
            .chain(self.summary().map(str::to_owned))
            .collect()
    }
}

impl AddonManifest {
    /// Declared capabilities plus those the manifest implies (a credential or a secret setting
    /// implies `secrets`).
    pub fn capability_report(&self) -> CapabilityReport {
        if !self.kind.is_native() {
            return CapabilityReport::NotNative;
        }
        let mut items: Vec<Capability> = self
            .capabilities
            .as_ref()
            .map(Capabilities::fields)
            .into_iter()
            .flatten()
            .filter_map(|(kind, value)| {
                Some(Capability {
                    kind,
                    details: value?.entries()?,
                    implied: false,
                })
            })
            .collect();
        let secrets = self.implied_secrets();
        if !secrets.is_empty()
            && !items
                .iter()
                .any(|item| item.kind == CapabilityKind::Secrets)
        {
            items.push(Capability {
                kind: CapabilityKind::Secrets,
                details: secrets,
                implied: true,
            });
        }
        if self.capabilities.is_some() {
            CapabilityReport::Declared(items)
        } else {
            CapabilityReport::Undeclared(items)
        }
    }

    /// What the extension stores as secrets without declaring it.
    fn implied_secrets(&self) -> Vec<String> {
        let credential = self
            .credential_help
            .as_ref()
            .map(|_| "the credential its document search asks for".to_owned());
        credential
            .into_iter()
            .chain(
                self.settings
                    .iter()
                    .filter(|setting| setting.kind == SettingType::Secret)
                    .map(|setting| format!("the setting “{}”", setting.title)),
            )
            .collect()
    }

    /// Capabilities of `self` that `previous` (the installed version) did not have. Empty when
    /// `previous` declared nothing: an undeclared extension could already do anything.
    pub fn added_capabilities(&self, previous: &Self) -> Vec<Capability> {
        let CapabilityReport::Declared(old) = previous.capability_report() else {
            return Vec::new();
        };
        self.capability_report()
            .items()
            .iter()
            .filter(|item| item.adds_to(&old))
            .cloned()
            .collect()
    }

    /// Why installing `self` over `previous` needs the user's trust again, if it does.
    pub fn trust_change(&self, previous: &Self) -> Option<TrustChange> {
        if !self.kind.is_native() {
            None
        } else if !previous.kind.is_native() {
            Some(TrustChange::BecomesNative)
        } else if previous.capabilities.is_some() && self.capabilities.is_none() {
            Some(TrustChange::StopsDeclaring)
        } else if !self.added_capabilities(previous).is_empty() {
            Some(TrustChange::MoreCapabilities)
        } else if previous.capabilities.is_some() && self.widens_access(previous) {
            Some(TrustChange::MoreAccess)
        } else {
            None
        }
    }

    /// Whether its commands may read or edit more of the open file than those of `previous`.
    fn widens_access(&self, previous: &Self) -> bool {
        let before = previous.maximum_access();
        before.union(self.maximum_access()) != before
    }

    /// The features it adds to the editor, one line each.
    pub fn contribution_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let mut push = |label: &str, names: Vec<String>| {
            if !names.is_empty() {
                lines.push(format!("{label}: {}", names.join(", ")));
            }
        };
        push(
            "Commands",
            self.commands
                .iter()
                .map(|command| {
                    let access = command.access.unwrap_or(self.editor_access);
                    access.describe().map_or_else(
                        || command.label.clone(),
                        |access| format!("{} ({access})", command.label),
                    )
                })
                .collect(),
        );
        push(
            "Views",
            self.views.iter().map(|view| view.title.clone()).collect(),
        );
        push(
            "Editors",
            self.editors
                .iter()
                .map(|editor| {
                    if editor.extensions.is_empty() {
                        editor.title.clone()
                    } else {
                        format!("{} (.{})", editor.title, editor.extensions.join(", ."))
                    }
                })
                .collect(),
        );
        push(
            "Document search",
            self.document_search
                .iter()
                .map(|_| self.name.clone())
                .collect(),
        );
        push(
            "Language tools",
            self.language_tools
                .iter()
                .map(|tool| format!("{} ({})", tool.id, tool.files.join(", ")))
                .collect(),
        );
        lines
    }
}

#[cfg(test)]
mod tests;
